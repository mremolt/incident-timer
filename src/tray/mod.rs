//! Top bar / system tray app (the default command).
//!
//! The logic lives in `core` (pure state), `present` (per-platform
//! presentation), `icon` (pixels) and `controller` (services behind traits),
//! all tested headlessly. This file is the thin, untested layer: the tao
//! event loop and the real tray icon, menu and settings window process.

mod controller;
mod core;
mod icon;
#[cfg(test)]
mod icon_files;
mod present;

use std::fs::File;
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use jiff::ZonedDateTime;
use tao::event::{Event as TaoEvent, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::autostart::{self, SystemAutostart};
use crate::logfile;
use crate::notify::SystemNotifier;
pub use controller::ConfigFile;
use controller::{Controller, Desktop, Files, MenuAction, Services, TrayView};
use present::{IconKind, Platform, Presentation};

const ID_START_STOP: &str = "start-stop";
const ID_CHECKED: &str = "checked";
const ID_SETTINGS: &str = "settings";
const ID_OPEN_CONFIG: &str = "open-config";
const ID_OPEN_LOG: &str = "open-log";
const ID_QUIT: &str = "quit";
/// Followed by the preset name.
const ID_PRESET: &str = "preset:";
/// Menu position of the first preset item (after status, separator,
/// Start/Stop, I checked, separator).
const PRESETS_AT: usize = 5;

fn menu_action(id: &str) -> Option<MenuAction> {
    if let Some(name) = id.strip_prefix(ID_PRESET) {
        return Some(MenuAction::SelectPreset(name.to_owned()));
    }
    Some(match id {
        ID_START_STOP => MenuAction::StartStop,
        ID_CHECKED => MenuAction::Checked,
        ID_SETTINGS => MenuAction::Settings,
        ID_OPEN_CONFIG => MenuAction::OpenConfig,
        ID_OPEN_LOG => MenuAction::OpenLog,
        ID_QUIT => MenuAction::Quit,
        _ => return None,
    })
}

enum UserEvent {
    Menu(MenuEvent),
    /// Sent once per second by the ticker thread.
    Tick,
}

type App = Controller<TrayIconView, SystemNotifier, SystemAutostart, ProcessDesktop>;

pub fn run(config: ConfigFile) -> Result<()> {
    let lock_dir = dirs::runtime_dir().unwrap_or_else(std::env::temp_dir);
    let _lock = single_instance_lock(&lock_dir)?;
    let files = Files {
        log: logfile::default_path(),
        state: crate::state::default_path(),
    };
    if let Some(log) = &files.log
        && let Err(e) = logfile::init(log)
    {
        logfile::warn(format_args!("{e:#}"));
    }
    logfile::info(format_args!(
        "Incident Timer {} started, config {}",
        env!("CARGO_PKG_VERSION"),
        config.path().display()
    ));
    if let Err(e) = crate::config::create_if_missing(config.path()) {
        logfile::warn(format_args!("{e:#}"));
    }

    std::thread::spawn(crate::notify::request_permission);

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    // macOS: a menu bar app, no Dock icon or app menu.
    #[cfg(target_os = "macos")]
    let event_loop = {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        let mut event_loop = event_loop;
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
        event_loop
    };
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = proxy.send_event(UserEvent::Menu(e));
    })));

    // tao's `ControlFlow::WaitUntil` doesn't arm a timer on Linux (it blocks
    // in GTK until some other event arrives), so wake the loop explicitly.
    let ticker = event_loop.create_proxy();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(until_next_second());
            if ticker.send_event(UserEvent::Tick).is_err() {
                break; // event loop is gone
            }
        }
    });

    let mut app: Option<App> = None;
    let mut init_error: Option<anyhow::Error> = None;

    event_loop.run(move |event, _target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            TaoEvent::NewEvents(StartCause::Init) => {
                let services = TrayIconView::new().map(|view| Services {
                    view,
                    notifier: SystemNotifier,
                    autostart: autostart::system(),
                    desktop: ProcessDesktop::default(),
                });
                match services {
                    Ok(services) => {
                        app = Some(Controller::new(
                            config.clone(),
                            files.clone(),
                            Platform::CURRENT,
                            services,
                            &ZonedDateTime::now(),
                        ));
                    }
                    Err(e) => {
                        init_error = Some(e);
                        *control_flow = ControlFlow::ExitWithCode(2);
                    }
                }
            }
            TaoEvent::UserEvent(UserEvent::Tick) => {
                if let Some(a) = app.as_mut() {
                    a.tick(&ZonedDateTime::now());
                }
            }
            TaoEvent::UserEvent(UserEvent::Menu(e)) => {
                if let (Some(a), Some(action)) = (app.as_mut(), menu_action(e.id.as_ref()))
                    && a.on_menu(action, &ZonedDateTime::now())
                {
                    *control_flow = ControlFlow::Exit;
                }
            }
            TaoEvent::LoopDestroyed => {
                // tao then exits the process with the ExitWithCode code.
                if let Some(e) = init_error.take() {
                    crate::report_error(&e);
                }
            }
            _ => {}
        }
    })
}

/// The real tray icon and menu.
struct TrayIconView {
    tray: TrayIcon,
    menu: Menu,
    status: MenuItem,
    start_stop: MenuItem,
    checked: MenuItem,
    /// One check item per preset (none with fewer than two), followed by
    /// `presets_separator`.
    presets: Vec<CheckMenuItem>,
    presets_separator: PredefinedMenuItem,
    /// Re-apply the check marks on the next `show`.
    resync: bool,
    /// What is shown now; only changed parts are updated, since each menu
    /// update is a D-Bus round trip on Linux.
    last: Option<Presentation>,
}

impl TrayIconView {
    fn new() -> Result<Self> {
        let status = MenuItem::new("", false, None);
        let start_stop = MenuItem::with_id(ID_START_STOP, "Start", true, None);
        let checked = MenuItem::with_id(ID_CHECKED, "I checked – restart countdown", false, None);
        let menu = Menu::new();
        menu.append_items(&[
            &status,
            &PredefinedMenuItem::separator(),
            &start_stop,
            &checked,
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(ID_SETTINGS, "Settings…", true, None),
            &MenuItem::with_id(ID_OPEN_CONFIG, "Open config file", true, None),
            &MenuItem::with_id(ID_OPEN_LOG, "Open log file", true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(ID_QUIT, "Quit", true, None),
        ])?;

        let builder = with_icon(
            TrayIconBuilder::new(),
            make_icon(&IconKind::Glyph { active: false })?,
        );
        let tray = builder
            .with_id("incident-timer")
            .with_menu(Box::new(menu.clone()))
            .with_tooltip("Incident Timer")
            .build()
            .context("cannot create top bar icon (is an AppIndicator/tray host running?)")?;
        Ok(TrayIconView {
            tray,
            menu,
            status,
            start_stop,
            checked,
            presets: Vec::new(),
            presets_separator: PredefinedMenuItem::separator(),
            resync: false,
            last: None,
        })
    }

    /// Replaces the preset items (the list changed).
    fn rebuild_presets(&mut self, names: &[String], selected: Option<usize>) -> Result<()> {
        if !self.presets.is_empty() {
            for item in self.presets.drain(..) {
                self.menu.remove(&item)?;
            }
            self.menu.remove(&self.presets_separator)?;
        }
        if names.is_empty() {
            return Ok(());
        }
        for (i, name) in names.iter().enumerate() {
            let id = format!("{ID_PRESET}{name}");
            let item = CheckMenuItem::with_id(id, menu_text(name), true, selected == Some(i), None);
            self.menu.insert(&item, PRESETS_AT + i)?;
            self.presets.push(item);
        }
        self.menu
            .insert(&self.presets_separator, PRESETS_AT + names.len())?;
        Ok(())
    }
}

impl TrayView for TrayIconView {
    fn show(&mut self, p: &Presentation) {
        let old = self.last.take();
        let same =
            |eq: fn(&Presentation, &Presentation) -> bool| old.as_ref().is_some_and(|o| eq(o, p));
        if !same(|a, b| a.icon == b.icon)
            && let Err(e) = make_icon(&p.icon)
                .and_then(|icon| set_icon(&self.tray, icon).context("cannot set tray icon"))
        {
            logfile::warn(format_args!("{e:#}"));
        }
        if !same(|a, b| a.title == b.title) {
            self.tray.set_title(p.title.as_deref());
        }
        if !same(|a, b| a.tooltip == b.tooltip) {
            let _ = self.tray.set_tooltip(Some(&p.tooltip));
        }
        if !same(|a, b| a.status == b.status) {
            self.status.set_text(menu_text(&p.status));
        }
        if !same(|a, b| a.start_stop == b.start_stop) {
            self.start_stop.set_text(menu_text(&p.start_stop));
        }
        if !same(|a, b| a.checked_enabled == b.checked_enabled) {
            self.checked.set_enabled(p.checked_enabled);
        }
        if !same(|a, b| a.presets == b.presets) {
            if let Err(e) = self.rebuild_presets(&p.presets, p.selected_preset) {
                logfile::warn(format_args!("cannot update the preset menu: {e}"));
            }
        } else if self.resync || !same(|a, b| a.selected_preset == b.selected_preset) {
            for (i, item) in self.presets.iter().enumerate() {
                item.set_checked(p.selected_preset == Some(i));
            }
        }
        self.resync = false;
        self.last = Some(p.clone());
    }

    fn resync_checks(&mut self) {
        self.resync = true;
    }
}

/// Settings window as a child process (so it doesn't fight the tray's
/// event loop), and files opened with the OS default app.
#[derive(Default)]
struct ProcessDesktop {
    settings_window: Option<Child>,
}

impl Desktop for ProcessDesktop {
    fn open_settings(&mut self, config: &Path) {
        if let Some(child) = self.settings_window.as_mut()
            && matches!(child.try_wait(), Ok(None))
        {
            return; // already open
        }
        let spawned = std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg("settings")
                .arg("--config")
                .arg(config)
                .spawn()
        });
        match spawned {
            Ok(child) => self.settings_window = Some(child),
            Err(e) => logfile::warn(format_args!("cannot open settings window: {e}")),
        }
    }

    fn open_file(&mut self, path: &Path) {
        if let Err(e) = open::that_detached(path) {
            logfile::warn(format_args!("cannot open {}: {e}", path.display()));
        }
    }

    fn tick(&mut self) {
        // Reap the settings window process once it has been closed.
        if let Some(child) = self.settings_window.as_mut()
            && !matches!(child.try_wait(), Ok(None))
        {
            self.settings_window = None;
        }
    }
}

/// Menu labels treat `&` as a mnemonic marker on every platform (GTK shows
/// it as `_`); `&&` is a literal `&`, e.g. in a preset name.
fn menu_text(s: &str) -> String {
    s.replace('&', "&&")
}

fn make_icon(kind: &IconKind) -> Result<Icon> {
    let size = u32::from(icon::SIZE);
    Icon::from_rgba(icon::render(kind), size, size).map_err(|e| anyhow!("bad icon: {e}"))
}

// macOS draws the icon as a template image: only its alpha channel counts,
// tinted to match the menu bar (light or dark).
#[cfg(target_os = "macos")]
fn with_icon(builder: TrayIconBuilder, icon: Icon) -> TrayIconBuilder {
    builder.with_icon_templated(icon)
}
#[cfg(target_os = "macos")]
fn set_icon(tray: &TrayIcon, icon: Icon) -> tray_icon::Result<()> {
    tray.set_icon_templated(Some(icon))
}
#[cfg(not(target_os = "macos"))]
fn with_icon(builder: TrayIconBuilder, icon: Icon) -> TrayIconBuilder {
    builder.with_icon(icon)
}
#[cfg(not(target_os = "macos"))]
fn set_icon(tray: &TrayIcon, icon: Icon) -> tray_icon::Result<()> {
    tray.set_icon(Some(icon))
}

fn until_next_second() -> Duration {
    let ms = 1000 - u64::from(jiff::Timestamp::now().subsec_millisecond().unsigned_abs()).min(999);
    Duration::from_millis(ms)
}

/// Held for the app's lifetime; a second instance fails to get it.
fn single_instance_lock(dir: &Path) -> Result<File> {
    let path = dir.join("incident-timer-tray.lock");
    // No truncation: on Windows that fails while another process holds the lock.
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("cannot create {}", path.display()))?;
    file.try_lock().map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => anyhow!("Incident Timer is already running"),
        std::fs::TryLockError::Error(e) => {
            anyhow!(e).context(format!("cannot lock {}", path.display()))
        }
    })?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_instance_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("incident-timer-test-{}-lock", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = single_instance_lock(&dir).unwrap();
        let err = single_instance_lock(&dir).unwrap_err();
        assert!(err.to_string().contains("already running"));
        drop(first);
        assert!(single_instance_lock(&dir).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn menu_text_keeps_ampersands() {
        assert_eq!(menu_text("Late & night"), "Late && night");
    }

    #[test]
    fn every_menu_id_maps_to_an_action() {
        for id in [
            ID_START_STOP,
            ID_CHECKED,
            ID_SETTINGS,
            ID_OPEN_CONFIG,
            ID_OPEN_LOG,
            ID_QUIT,
        ] {
            assert!(menu_action(id).is_some(), "{id}");
        }
        assert_eq!(menu_action("status"), None);
        assert_eq!(
            menu_action("preset:Late: 2"),
            Some(MenuAction::SelectPreset("Late: 2".into()))
        );
    }
}
