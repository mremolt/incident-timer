//! Glue between the pure tray state and the outside world: the config file,
//! notifications, start at login, the settings window and the tray itself.
//! Every outside service is a trait, so the whole flow is tested with fakes
//! on every OS.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::ZonedDateTime;

use super::core::{ConfigProblem, TrayState};
use super::present::{Platform, Presentation, present};
use crate::autostart::Autostart;
use crate::config::{self, Notice, Settings};
use crate::logfile;
use crate::notify::Notifier;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    StartStop,
    Checked,
    Settings,
    OpenConfig,
    OpenLog,
    ToggleAutostart,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartState {
    Unsupported,
    Off,
    On,
}

/// The tray icon and its menu.
pub trait TrayView {
    fn show(&mut self, p: &Presentation);
    fn set_autostart(&mut self, state: AutostartState);
}

/// Opening windows and files.
pub trait Desktop {
    /// Opens the settings window (or leaves an open one alone).
    fn open_settings(&mut self, config: &Path);
    fn open_file(&mut self, path: &Path);
    /// Called every tick, e.g. to reap a closed settings window.
    fn tick(&mut self) {}
}

pub struct Services<V, N, A, D> {
    pub view: V,
    pub notifier: N,
    pub autostart: A,
    pub desktop: D,
}

/// The config file, re-read whenever its modification time changes.
#[derive(Debug, Clone)]
pub struct ConfigFile {
    path: PathBuf,
    /// Given with `--config`: start-at-login passes it on.
    explicit: bool,
    mtime: Option<SystemTime>,
}

impl ConfigFile {
    /// The OS default location; start at login doesn't pass it on.
    pub fn default_location(path: PathBuf) -> Self {
        ConfigFile {
            path,
            explicit: false,
            mtime: None,
        }
    }

    /// Given with `--config`; start at login passes it on.
    pub fn explicit(path: PathBuf) -> Self {
        ConfigFile {
            explicit: true,
            ..ConfigFile::default_location(path)
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads the file if it changed since the last call (always with
    /// `force`); `None` if unchanged. Errors carry their message, if any.
    fn load_if_changed(
        &mut self,
        force: bool,
    ) -> Option<Result<Settings, (ConfigProblem, Option<String>)>> {
        let mtime = std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok();
        if !force && mtime == self.mtime {
            return None;
        }
        self.mtime = mtime;
        let invalid = |e: anyhow::Error| (ConfigProblem::Invalid, Some(format!("{e:#}")));
        let loaded = match config::load(&self.path, false) {
            Ok(f) if f.interval.is_none() || f.end.is_none() => {
                Err((ConfigProblem::Incomplete, None))
            }
            Ok(f) => config::resolve(&f, &self.path.display().to_string()).map_err(invalid),
            Err(e) => Err(invalid(e)),
        };
        Some(loaded)
    }

    fn arg(&self) -> Option<&Path> {
        self.explicit.then_some(self.path.as_path())
    }
}

pub struct Controller<V, N, A, D> {
    state: TrayState,
    config: ConfigFile,
    log: Option<PathBuf>,
    platform: Platform,
    services: Services<V, N, A, D>,
    shown: Option<Presentation>,
    shown_autostart: Option<AutostartState>,
    /// The config error last shown as a notification (shown once each).
    notified_error: Option<String>,
}

impl<V: TrayView, N: Notifier, A: Autostart, D: Desktop> Controller<V, N, A, D> {
    pub fn new(
        config: ConfigFile,
        log: Option<PathBuf>,
        platform: Platform,
        services: Services<V, N, A, D>,
        now: &ZonedDateTime,
    ) -> Self {
        let mut c = Controller {
            state: TrayState::new(),
            config,
            log,
            platform,
            services,
            shown: None,
            shown_autostart: None,
            notified_error: None,
        };
        // Repoint an enabled start-at-login entry whose program is gone
        // (e.g. the binary was moved). An entry for another existing build is
        // left alone, so trying out a build doesn't take it over.
        let autostart = &mut c.services.autostart;
        if autostart.is_enabled()
            && autostart.target().is_none_or(|t| !t.exists())
            && let Err(e) = autostart.enable(c.config.arg())
        {
            logfile::warn(format_args!("{e:#}"));
        }
        c.reload_config(true, now);
        c.show_autostart();
        c.refresh(now);
        c
    }

    /// Returns `true` when the app should quit.
    pub fn on_menu(&mut self, action: MenuAction, now: &ZonedDateTime) -> bool {
        match action {
            MenuAction::StartStop if self.state.is_running() => {
                self.state.stop();
                // Show a config problem that was ignored while running.
                self.reload_config(true, now);
            }
            MenuAction::StartStop => {
                self.reload_config(true, now);
                if !self.state.start(now.clone()) {
                    self.services.desktop.open_settings(&self.config.path);
                }
            }
            MenuAction::Checked => self.state.checked(now.clone()),
            MenuAction::Settings => self.services.desktop.open_settings(&self.config.path),
            MenuAction::OpenConfig => {
                if let Err(e) = config::create_if_missing(&self.config.path) {
                    logfile::warn(format_args!("{e:#}"));
                }
                self.services.desktop.open_file(&self.config.path);
            }
            MenuAction::OpenLog => {
                if let Some(log) = &self.log {
                    self.services.desktop.open_file(log);
                }
            }
            MenuAction::ToggleAutostart => {
                let autostart = &mut self.services.autostart;
                let result = if autostart.is_enabled() {
                    autostart.disable()
                } else {
                    autostart.enable(self.config.arg())
                };
                if let Err(e) = result {
                    logfile::warn(format_args!("{e:#}"));
                }
                // Also resets a check mark the menu toggled on its own.
                self.shown_autostart = None;
                self.show_autostart();
            }
            MenuAction::Quit => return true,
        }
        self.refresh(now);
        false
    }

    /// Call about once per second.
    pub fn tick(&mut self, now: &ZonedDateTime) {
        self.services.desktop.tick();
        self.reload_config(false, now);
        // Changed elsewhere, e.g. in the settings window or Windows Settings.
        self.show_autostart();
        if let Some(notice) = self.state.tick(now) {
            self.services.notifier.notify(notice);
        }
        self.refresh(now);
    }

    fn reload_config(&mut self, force: bool, now: &ZonedDateTime) {
        let Some(loaded) = self.config.load_if_changed(force) else {
            return;
        };
        match &loaded {
            Err((_, Some(message))) => {
                logfile::warn(message);
                // Once per distinct error, not on every reload of the same file.
                if self.notified_error.as_ref() != Some(message) {
                    self.services.notifier.notify(config_error_notice(message));
                    self.notified_error = Some(message.clone());
                }
            }
            Ok(_) => self.notified_error = None,
            Err((_, None)) => {}
        }
        self.state
            .apply_config(loaded.map_err(|(problem, _)| problem), now);
    }

    fn show_autostart(&mut self) {
        let autostart = &self.services.autostart;
        let state = match (autostart.supported(), autostart.is_enabled()) {
            (false, _) => AutostartState::Unsupported,
            (true, false) => AutostartState::Off,
            (true, true) => AutostartState::On,
        };
        if self.shown_autostart != Some(state) {
            self.services.view.set_autostart(state);
            self.shown_autostart = Some(state);
        }
    }

    /// Updates the tray, but only if something visible changed.
    fn refresh(&mut self, now: &ZonedDateTime) {
        let p = present(&self.state.view(now), self.platform);
        if self.shown.as_ref() != Some(&p) {
            self.services.view.show(&p);
            self.shown = Some(p);
        }
    }

    #[cfg(test)]
    fn services(&self) -> &Services<V, N, A, D> {
        &self.services
    }
}

/// Shown when the config file can't be used (also when the tray starts at
/// login, where no one would see a warning otherwise).
fn config_error_notice(message: &str) -> Notice {
    Notice {
        title: "Incident Timer: config problem".to_owned(),
        message: format!("{message}\nFix it via Settings… in the tray menu."),
        sound: false,
        persistent: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Notice;
    use crate::tray::core::tests::at;
    use crate::tray::present::IconKind;
    use anyhow::{Result, bail};

    #[derive(Default)]
    struct FakeView {
        shown: Vec<Presentation>,
        autostart: Option<AutostartState>,
    }
    impl TrayView for FakeView {
        fn show(&mut self, p: &Presentation) {
            self.shown.push(p.clone());
        }
        fn set_autostart(&mut self, state: AutostartState) {
            self.autostart = Some(state);
        }
    }

    #[derive(Default)]
    struct FakeNotifier(Vec<Notice>);
    impl Notifier for FakeNotifier {
        fn notify(&mut self, notice: Notice) {
            self.0.push(notice);
        }
    }

    #[derive(Default)]
    struct FakeAutostart {
        enabled: bool,
        /// The program the entry starts.
        target: Option<PathBuf>,
        fail: bool,
        /// The `config` argument of every `enable` call.
        enables: Vec<Option<PathBuf>>,
    }
    impl Autostart for FakeAutostart {
        fn supported(&self) -> bool {
            true
        }
        fn is_enabled(&self) -> bool {
            self.enabled
        }
        fn target(&self) -> Option<PathBuf> {
            self.target.clone()
        }
        fn enable(&mut self, config: Option<&Path>) -> Result<()> {
            self.enables.push(config.map(Path::to_owned));
            if self.fail {
                bail!("no permission");
            }
            self.enabled = true;
            Ok(())
        }
        fn disable(&mut self) -> Result<()> {
            self.enabled = false;
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeDesktop {
        settings_opened: usize,
        files_opened: Vec<PathBuf>,
        ticks: usize,
    }
    impl Desktop for FakeDesktop {
        fn open_settings(&mut self, _config: &Path) {
            self.settings_opened += 1;
        }
        fn open_file(&mut self, path: &Path) {
            self.files_opened.push(path.to_owned());
        }
        fn tick(&mut self) {
            self.ticks += 1;
        }
    }

    type TestController = Controller<FakeView, FakeNotifier, FakeAutostart, FakeDesktop>;

    /// A config file in a fresh directory (tests run in parallel).
    struct Fixture {
        dir: PathBuf,
    }
    impl Fixture {
        fn new(name: &str, content: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "incident-timer-test-{}-tray-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let f = Fixture { dir };
            f.write(content, 0);
            f
        }
        fn path(&self) -> PathBuf {
            self.dir.join("config.toml")
        }
        /// Writes the file with an mtime `age` seconds in the future, so a
        /// rewrite within the same clock tick is still seen as a change.
        fn write(&self, content: &str, age: u64) {
            std::fs::write(self.path(), content).unwrap();
            let mtime = SystemTime::now() + std::time::Duration::from_secs(age);
            std::fs::File::options()
                .write(true)
                .open(self.path())
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        }
        fn controller(&self, platform: Platform, autostart: FakeAutostart) -> TestController {
            let services = Services {
                view: FakeView::default(),
                notifier: FakeNotifier::default(),
                autostart,
                desktop: FakeDesktop::default(),
            };
            Controller::new(
                ConfigFile::default_location(self.path()),
                Some(self.dir.join("incident-timer.log")),
                platform,
                services,
                &at(9, 0, 0),
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const VALID: &str = "interval = \"15m\"\nend = \"10:00\"\n";

    fn last(c: &TestController) -> &Presentation {
        c.services().view.shown.last().unwrap()
    }

    #[test]
    fn unconfigured_start_opens_settings() {
        let f = Fixture::new("unconfigured", "");
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        assert_eq!(last(&c).status, "Not configured – open Settings");
        assert!(!c.on_menu(MenuAction::StartStop, &at(9, 0, 0)));
        assert_eq!(c.services().desktop.settings_opened, 1);
        assert_eq!(last(&c).start_stop, "Start");
    }

    #[test]
    fn full_run_on_linux() {
        let f = Fixture::new("linux", VALID);
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        assert_eq!(last(&c).status, "Stopped");

        c.on_menu(MenuAction::StartStop, &at(9, 0, 0));
        let p = last(&c);
        assert_eq!(p.title.as_deref(), Some("15:00"));
        assert_eq!((p.start_stop, p.checked_enabled), ("Stop", true));

        c.tick(&at(9, 5, 30));
        assert_eq!(last(&c).title.as_deref(), Some("09:30"));
        assert_eq!(c.services().notifier.0.len(), 0);

        c.tick(&at(9, 15, 0));
        assert_eq!(c.services().notifier.0.len(), 1);

        c.on_menu(MenuAction::Checked, &at(9, 20, 0));
        assert_eq!(last(&c).title.as_deref(), Some("15:00"));

        c.tick(&at(10, 0, 0));
        let notices = &c.services().notifier.0;
        assert_eq!(notices.len(), 2);
        assert!(notices[1].title.ends_with("(last reminder)"));
        let p = last(&c);
        assert_eq!(p.title, None);
        assert_eq!(p.status, "Stopped – end time reached");
        assert_eq!(c.services().desktop.ticks, 3);
    }

    #[test]
    fn windows_shows_a_badge_and_tooltip() {
        let f = Fixture::new("windows", VALID);
        let mut c = f.controller(Platform::Windows, FakeAutostart::default());
        c.on_menu(MenuAction::StartStop, &at(9, 0, 0));
        c.tick(&at(9, 2, 30));
        let p = last(&c);
        assert_eq!(p.title, None);
        assert_eq!(
            p.icon,
            IconKind::Badge {
                running: true,
                text: Some("13".into())
            }
        );
        assert!(p.tooltip.contains("13 min left"), "{}", p.tooltip);
    }

    #[test]
    fn only_changes_reach_the_view() {
        let f = Fixture::new("changes", VALID);
        let mut c = f.controller(Platform::Windows, FakeAutostart::default());
        c.on_menu(MenuAction::StartStop, &at(9, 0, 0));
        let before = c.services().view.shown.len();
        // Same minute on Windows: nothing visible changes.
        c.tick(&at(9, 0, 10));
        c.tick(&at(9, 0, 20));
        assert_eq!(c.services().view.shown.len(), before);
        c.tick(&at(9, 1, 1));
        assert_eq!(c.services().view.shown.len(), before + 1);
    }

    #[test]
    fn config_changes_apply_while_running() {
        let f = Fixture::new("reload", VALID);
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        c.on_menu(MenuAction::StartStop, &at(9, 0, 0));
        f.write("interval = \"5m\"\nend = \"10:00\"\n", 5);
        c.tick(&at(9, 1, 0));
        assert_eq!(last(&c).title.as_deref(), Some("04:00"));
        // A broken file keeps the timer going with the last good settings.
        f.write("interval = 5m", 10);
        c.tick(&at(9, 2, 0));
        assert_eq!(last(&c).title.as_deref(), Some("03:00"));
        c.on_menu(MenuAction::StartStop, &at(9, 2, 0));
        assert_eq!(last(&c).status, "Config error – open Settings");
    }

    #[test]
    fn toggles_autostart() {
        let f = Fixture::new("autostart", VALID);
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        assert_eq!(c.services().view.autostart, Some(AutostartState::Off));
        c.on_menu(MenuAction::ToggleAutostart, &at(9, 0, 0));
        assert_eq!(c.services().view.autostart, Some(AutostartState::On));
        // Not given with --config: the entry uses the default location.
        assert_eq!(c.services().autostart.enables, vec![None]);
        c.on_menu(MenuAction::ToggleAutostart, &at(9, 0, 0));
        assert_eq!(c.services().view.autostart, Some(AutostartState::Off));
    }

    #[test]
    fn failed_autostart_stays_off() {
        let f = Fixture::new("autostart-fail", VALID);
        let failing = FakeAutostart {
            fail: true,
            ..FakeAutostart::default()
        };
        let mut c = f.controller(Platform::Linux, failing);
        c.on_menu(MenuAction::ToggleAutostart, &at(9, 0, 0));
        assert_eq!(c.services().view.autostart, Some(AutostartState::Off));
    }

    fn launch_with(f: &Fixture, autostart: FakeAutostart) -> TestController {
        let services = Services {
            view: FakeView::default(),
            notifier: FakeNotifier::default(),
            autostart,
            desktop: FakeDesktop::default(),
        };
        Controller::new(
            ConfigFile::explicit(f.path()),
            None,
            Platform::Linux,
            services,
            &at(9, 0, 0),
        )
    }

    #[test]
    fn repoints_an_autostart_entry_whose_program_is_gone() {
        let f = Fixture::new("autostart-gone", VALID);
        let stale = FakeAutostart {
            enabled: true,
            target: Some(f.dir.join("moved-away")),
            ..FakeAutostart::default()
        };
        let c = launch_with(&f, stale);
        assert_eq!(c.services().autostart.enables, vec![Some(f.path())]);
        assert_eq!(c.services().view.autostart, Some(AutostartState::On));
    }

    #[test]
    fn leaves_an_autostart_entry_for_another_existing_build_alone() {
        let f = Fixture::new("autostart-other", VALID);
        let other = FakeAutostart {
            enabled: true,
            target: Some(f.path()), // any existing file
            ..FakeAutostart::default()
        };
        let c = launch_with(&f, other);
        assert_eq!(
            c.services().autostart.enables,
            Vec::<Option<PathBuf>>::new()
        );
    }

    fn config_notices(c: &TestController) -> Vec<&Notice> {
        c.services()
            .notifier
            .0
            .iter()
            .filter(|n| n.title.contains("config problem"))
            .collect()
    }

    #[test]
    fn config_errors_are_notified_once_each() {
        let f = Fixture::new("config-notice", "interval = 5m\n");
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        // Broken at launch (e.g. at login): notified.
        assert_eq!(config_notices(&c).len(), 1);
        assert!(config_notices(&c)[0].message.contains("Settings…"));
        assert_eq!(last(&c).status, "Config error – open Settings");
        // Saved again with the same error: no repeat.
        f.write("interval = 5m\n", 5);
        c.tick(&at(9, 0, 1));
        assert_eq!(config_notices(&c).len(), 1);
        // Fixed, then broken again: notified again.
        f.write(VALID, 10);
        c.tick(&at(9, 0, 2));
        f.write("interval = 5m\n", 15);
        c.tick(&at(9, 0, 3));
        assert_eq!(config_notices(&c).len(), 2);
    }

    #[test]
    fn a_fresh_config_can_start_right_away() {
        let f = Fixture::new("fresh", config::TEMPLATE);
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        assert_eq!(config_notices(&c).len(), 0);
        assert_eq!(last(&c).status, "Stopped");
        c.on_menu(MenuAction::StartStop, &at(9, 0, 0));
        assert_eq!(last(&c).title.as_deref(), Some("15:00"));
        assert_eq!(c.services().desktop.settings_opened, 0);
    }

    #[test]
    fn an_incomplete_config_is_not_an_error() {
        let f = Fixture::new("config-incomplete", "# nothing set yet\n");
        let c = f.controller(Platform::Linux, FakeAutostart::default());
        assert_eq!(config_notices(&c).len(), 0);
        assert_eq!(last(&c).status, "Not configured – open Settings");
    }

    #[test]
    fn picks_up_autostart_changed_elsewhere() {
        let f = Fixture::new("autostart-elsewhere", VALID);
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        assert_eq!(c.services().view.autostart, Some(AutostartState::Off));
        // E.g. switched on in the settings window.
        c.services.autostart.enabled = true;
        c.tick(&at(9, 0, 1));
        assert_eq!(c.services().view.autostart, Some(AutostartState::On));
    }

    #[test]
    fn opens_the_log_file() {
        let f = Fixture::new("open-log", VALID);
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        c.on_menu(MenuAction::OpenLog, &at(9, 0, 0));
        assert_eq!(
            c.services().desktop.files_opened,
            vec![f.dir.join("incident-timer.log")]
        );
    }

    #[test]
    fn opens_settings_and_config_file() {
        let f = Fixture::new("open", VALID);
        let mut c = f.controller(Platform::Linux, FakeAutostart::default());
        c.on_menu(MenuAction::Settings, &at(9, 0, 0));
        c.on_menu(MenuAction::OpenConfig, &at(9, 0, 0));
        assert_eq!(c.services().desktop.settings_opened, 1);
        assert_eq!(c.services().desktop.files_opened, vec![f.path()]);
        assert!(c.on_menu(MenuAction::Quit, &at(9, 0, 0)));
    }
}
