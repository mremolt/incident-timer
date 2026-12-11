//! Top bar / system tray mode (`incident-timer tray`).
//!
//! Shows a countdown next to the icon and a menu with start/stop,
//! "I checked", settings and start-at-login. Settings come from the config
//! file, which is re-read whenever it changes on disk.

use std::fs::File;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, anyhow};
use jiff::ZonedDateTime;
use tao::event::{Event as TaoEvent, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::autostart;
use crate::config::{self, Notice, Overrides, Settings};
use crate::notify;
use crate::timer::{Event, Timer, format_countdown};

const ID_START_STOP: &str = "start-stop";
const ID_CHECKED: &str = "checked";
const ID_SETTINGS: &str = "settings";
const ID_OPEN_CONFIG: &str = "open-config";
const ID_AUTOSTART: &str = "autostart";
const ID_QUIT: &str = "quit";

enum UserEvent {
    Menu(MenuEvent),
    /// Sent once per second by the ticker thread.
    Tick,
}

enum Stopped {
    Idle,
    Finished,
}

/// Why there are no usable settings.
enum ConfigProblem {
    /// Interval or end time not set yet.
    Incomplete,
    /// The file doesn't parse or has invalid values.
    Invalid,
}

struct Items {
    status: MenuItem,
    start_stop: MenuItem,
    checked: MenuItem,
    autostart: CheckMenuItem,
}

struct App {
    config_path: PathBuf,
    explicit_config: bool,
    config_mtime: Option<SystemTime>,
    settings: Result<Settings, ConfigProblem>,
    timer: Option<Timer>,
    stopped: Stopped,
    tray: TrayIcon,
    items: Items,
    icons: [Icon; 2], // [stopped, running]
    label: String,
    status: String,
    icon_running: bool,
    settings_window: Option<Child>,
}

pub fn run(config_path: PathBuf, explicit_config: bool) -> Result<()> {
    let _lock = single_instance_lock()?;
    if let Err(e) = config::create_if_missing(&config_path) {
        eprintln!("warning: {e:#}");
    }
    // Keep the autostart entry pointing at the current binary location.
    if autostart::is_enabled() {
        let _ = autostart::enable(explicit_config.then_some(config_path.as_path()));
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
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
        match event {
            TaoEvent::NewEvents(StartCause::Init) => {
                match App::new(config_path.clone(), explicit_config) {
                    Ok(a) => {
                        println!(
                            "Incident Timer is running in the top bar. Config: {}",
                            config_path.display()
                        );
                        app = Some(a);
                    }
                    Err(e) => {
                        init_error = Some(e);
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }
            }
            // Tick only wakes the loop so the label refresh below runs
            // (tao's WaitUntil doesn't arm a timer on Linux).
            #[expect(clippy::match_same_arms, reason = "documents why Tick exists")]
            TaoEvent::UserEvent(UserEvent::Tick) => {}
            TaoEvent::UserEvent(UserEvent::Menu(e)) => {
                if let Some(a) = app.as_mut()
                    && a.on_menu(e.id.as_ref())
                {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
            }
            TaoEvent::LoopDestroyed => {
                if let Some(e) = init_error.take() {
                    eprintln!("error: {e:#}");
                    std::process::exit(2);
                }
                return;
            }
            _ => {}
        }
        if let Some(a) = app.as_mut() {
            a.tick();
            *control_flow = ControlFlow::Wait;
        }
    })
}

impl App {
    fn new(config_path: PathBuf, explicit_config: bool) -> Result<Self> {
        let items = Items {
            status: MenuItem::new("", false, None),
            start_stop: MenuItem::with_id(ID_START_STOP, "Start", true, None),
            checked: MenuItem::with_id(ID_CHECKED, "I checked – restart countdown", false, None),
            autostart: CheckMenuItem::with_id(
                ID_AUTOSTART,
                "Start at login",
                autostart::SUPPORTED,
                autostart::is_enabled(),
                None,
            ),
        };
        let menu = Menu::new();
        menu.append_items(&[
            &items.status,
            &PredefinedMenuItem::separator(),
            &items.start_stop,
            &items.checked,
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(ID_SETTINGS, "Settings…", true, None),
            &MenuItem::with_id(ID_OPEN_CONFIG, "Open config file", true, None),
            &items.autostart,
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(ID_QUIT, "Quit", true, None),
        ])?;

        let icons = [make_icon(false)?, make_icon(true)?];
        let tray = TrayIconBuilder::new()
            .with_id("incident-timer")
            .with_menu(Box::new(menu))
            .with_icon(icons[0].clone())
            .with_tooltip("Incident Timer")
            .build()
            .context("cannot create top bar icon (is an AppIndicator/tray host running?)")?;

        let mut app = App {
            config_path,
            explicit_config,
            config_mtime: None,
            settings: Err(ConfigProblem::Incomplete),
            timer: None,
            stopped: Stopped::Idle,
            tray,
            items,
            icons,
            label: String::new(),
            status: String::new(),
            icon_running: false,
            settings_window: None,
        };
        app.reload_config(true);
        app.refresh();
        Ok(app)
    }

    /// Returns true when the app should quit.
    fn on_menu(&mut self, id: &str) -> bool {
        match id {
            ID_START_STOP => {
                if self.timer.is_some() {
                    self.timer = None;
                    self.stopped = Stopped::Idle;
                } else {
                    self.start();
                }
            }
            ID_CHECKED => {
                if let Some(t) = self.timer.as_mut() {
                    t.restart(ZonedDateTime::now());
                }
            }
            ID_SETTINGS => self.open_settings(),
            ID_OPEN_CONFIG => {
                let _ = config::create_if_missing(&self.config_path);
                if let Err(e) = open::that_detached(&self.config_path) {
                    eprintln!("warning: cannot open config file: {e}");
                }
            }
            ID_AUTOSTART => {
                let want = self.items.autostart.is_checked();
                let result = if want {
                    autostart::enable(self.explicit_config.then_some(self.config_path.as_path()))
                } else {
                    autostart::disable()
                };
                if let Err(e) = result {
                    eprintln!("warning: {e:#}");
                }
                self.items.autostart.set_checked(autostart::is_enabled());
            }
            ID_QUIT => return true,
            _ => {}
        }
        self.refresh();
        false
    }

    fn start(&mut self) {
        self.reload_config(true);
        match &self.settings {
            Ok(s) => self.timer = Some(Timer::start(ZonedDateTime::now(), s.interval, s.end)),
            Err(_) => self.open_settings(),
        }
    }

    fn open_settings(&mut self) {
        if let Some(child) = self.settings_window.as_mut()
            && matches!(child.try_wait(), Ok(None))
        {
            return; // already open
        }
        let spawned = std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg("settings")
                .arg("--config")
                .arg(&self.config_path)
                .spawn()
        });
        match spawned {
            Ok(child) => self.settings_window = Some(child),
            Err(e) => eprintln!("warning: cannot open settings window: {e}"),
        }
    }

    /// Re-reads the config file if it changed (or always with `force`).
    fn reload_config(&mut self, force: bool) {
        let mtime = std::fs::metadata(&self.config_path)
            .and_then(|m| m.modified())
            .ok();
        if !force && mtime == self.config_mtime {
            return;
        }
        self.config_mtime = mtime;
        let loaded = match config::load(&self.config_path, false) {
            Ok(f) if f.interval.is_none() || f.end.is_none() => {
                Err((ConfigProblem::Incomplete, None))
            }
            Ok(f) => config::resolve(
                &Overrides::default(),
                &f,
                &self.config_path.display().to_string(),
            )
            .map_err(|e| (ConfigProblem::Invalid, Some(e))),
            Err(e) => Err((ConfigProblem::Invalid, Some(e))),
        };
        match loaded {
            Ok(s) => {
                if let Some(t) = self.timer.as_mut() {
                    t.reconfigure(&ZonedDateTime::now(), s.interval, s.end);
                }
                self.settings = Ok(s);
            }
            Err((problem, error)) => {
                if let Some(e) = error {
                    eprintln!("warning: {e:#}");
                }
                // Keep a running timer going with the last good settings.
                if self.timer.is_none() {
                    self.settings = Err(problem);
                }
            }
        }
    }

    fn tick(&mut self) {
        // Reap the settings window process once it has been closed.
        if let Some(child) = self.settings_window.as_mut()
            && !matches!(child.try_wait(), Ok(None))
        {
            self.settings_window = None;
        }
        self.reload_config(false);
        let now = ZonedDateTime::now();
        let event = self.timer.as_mut().and_then(|t| t.tick(&now));
        if let (Some(event), Ok(s)) = (event, &self.settings) {
            match event {
                Event::Reminder => deliver(s.notice.clone()),
                Event::Finished => {
                    let end = self
                        .timer
                        .as_ref()
                        .map(|t| t.end_at().strftime("%H:%M").to_string());
                    deliver(s.notice.final_reminder(&end.unwrap_or_default()));
                    self.timer = None;
                    self.stopped = Stopped::Finished;
                }
            }
        }
        self.refresh();
    }

    /// Updates label, icon and menu texts from the current state.
    fn refresh(&mut self) {
        let now = ZonedDateTime::now();
        let (label, status) = match (&self.timer, &self.settings) {
            (Some(t), _) => {
                let status = if t.ends_next() {
                    format!("Last reminder at {}", t.end_at().strftime("%H:%M"))
                } else {
                    format!(
                        "Next check at {} · ends {}",
                        t.next_event().strftime("%H:%M"),
                        t.end_at().strftime("%H:%M")
                    )
                };
                (format_countdown(t.remaining(&now)), status)
            }
            (None, Err(ConfigProblem::Incomplete)) => {
                (String::new(), "Not configured – open Settings".to_owned())
            }
            (None, Err(ConfigProblem::Invalid)) => {
                (String::new(), "Config error – open Settings".to_owned())
            }
            (None, Ok(_)) => (
                String::new(),
                match self.stopped {
                    Stopped::Idle => "Stopped".to_owned(),
                    Stopped::Finished => "Stopped – end time reached".to_owned(),
                },
            ),
        };

        let running = self.timer.is_some();
        if running != self.icon_running {
            let _ = self
                .tray
                .set_icon(Some(self.icons[usize::from(running)].clone()));
            self.icon_running = running;
        }
        if label != self.label {
            self.tray
                .set_title(if label.is_empty() { None } else { Some(&label) });
            self.label = label;
        }
        if status != self.status {
            self.items.status.set_text(&status);
            let _ = self
                .tray
                .set_tooltip(Some(format!("Incident Timer – {status}")));
            self.status = status;
        }
        self.items.start_stop.set_text(if self.timer.is_some() {
            "Stop"
        } else {
            "Start"
        });
        self.items.checked.set_enabled(self.timer.is_some());
    }
}

/// Sends a notification without blocking the UI thread.
fn deliver(notice: Notice) {
    std::thread::spawn(move || {
        if let Err(e) = notify::send(&notice) {
            eprintln!("warning: {e:#}");
        }
    });
}

fn until_next_second() -> Duration {
    let ms = 1000 - u64::from(jiff::Timestamp::now().subsec_millisecond().unsigned_abs()).min(999);
    Duration::from_millis(ms)
}

fn single_instance_lock() -> Result<File> {
    let dir = dirs::runtime_dir().unwrap_or_else(std::env::temp_dir);
    let path = dir.join("incident-timer-tray.lock");
    let file = File::create(&path).with_context(|| format!("cannot create {}", path.display()))?;
    file.try_lock()
        .map_err(|_| anyhow!("the top bar app is already running"))?;
    Ok(file)
}

/// White alarm-clock glyph (ring + hands), dimmed when stopped,
/// matching GNOME's monochrome top bar icons.
fn make_icon(active: bool) -> Result<Icon> {
    const N: u16 = 32;
    let n = f32::from(N);
    let alpha = if active { 1.0 } else { 0.55 };
    let c = n / 2.0;
    let mut rgba = Vec::with_capacity(usize::from(N) * usize::from(N) * 4);
    for y in 0..N {
        for x in 0..N {
            let (px, py) = (f32::from(x) + 0.5, f32::from(y) + 0.5);
            let ring = 2.0 - ((px - c).hypot(py - c + 1.0) - 11.0).abs();
            let hand_up = 1.6 - seg_dist(px, py, (c, c - 1.0), (c, c - 8.0));
            let hand_right = 1.6 - seg_dist(px, py, (c, c - 1.0), (c + 5.5, c - 1.0));
            let bell_l = 1.6 - seg_dist(px, py, (4.0, 7.0), (8.5, 2.5));
            let bell_r = 1.6 - seg_dist(px, py, (n - 4.0, 7.0), (n - 8.5, 2.5));
            let leg_l = 1.4 - seg_dist(px, py, (8.0, 27.0), (5.5, 30.0));
            let leg_r = 1.4 - seg_dist(px, py, (n - 8.0, 27.0), (n - 5.5, 30.0));
            let cov = [ring, hand_up, hand_right, bell_l, bell_r, leg_l, leg_r]
                .into_iter()
                .fold(0.0f32, f32::max)
                .clamp(0.0, 1.0);
            rgba.extend_from_slice(&[255, 255, 255, unit_to_u8(cov * alpha)]);
        }
    }
    Icon::from_rgba(rgba, u32::from(N), u32::from(N)).map_err(|e| anyhow!("bad icon: {e}"))
}

/// Maps 0.0..=1.0 to 0..=255 (input outside the range saturates).
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0.0..=255.0 first; f32 -> u8 `as` saturates anyway"
)]
fn unit_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn seg_dist(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((px - a.0) * dx + (py - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - (a.0 + t * dx)).hypot(py - (a.1 + t * dy))
}
