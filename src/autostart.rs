//! Start at login.
//!
//! - Linux: XDG autostart entry `~/.config/autostart/incident-timer.desktop`
//! - macOS: `LaunchAgent` `~/Library/LaunchAgents/incident-timer.tray.plist`
//! - Windows: value `Incident Timer` under
//!   `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
//!
//! The entry text generators are pure and compiled on every OS, so they're
//! tested everywhere; so is the file-based backend (Linux, macOS). Only the
//! registry backend is Windows-only.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};

/// Start-at-login service; faked in tests.
pub trait Autostart {
    /// False if this OS has no implementation (the menu item is disabled).
    fn supported(&self) -> bool;
    fn is_enabled(&self) -> bool;
    /// The program the entry starts, if there is one and it can be read back.
    fn target(&self) -> Option<PathBuf>;
    /// Starts the tray at login, with `--config` if `config` is given.
    fn enable(&mut self, config: Option<&Path>) -> Result<()>;
    fn disable(&mut self) -> Result<()>;
}

/// Entry text generators. Each OS uses one, but all are compiled and tested
/// everywhere.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "each OS uses only its own entry format")
)]
mod entry {
    use std::path::{Path, PathBuf};

    /// `LaunchAgent` label (and plist file name) on macOS.
    pub const LAUNCH_AGENT_LABEL: &str = "incident-timer.tray";

    /// Arguments to start the tray: none, unless a config file was given.
    fn tray_args(config: Option<&Path>) -> Vec<String> {
        config
            .map(|c| vec!["--config".to_owned(), c.to_string_lossy().into_owned()])
            .unwrap_or_default()
    }

    /// XDG autostart `.desktop` entry.
    pub fn desktop_entry(exe: &Path, config: Option<&Path>) -> String {
        let exec = std::iter::once(exe.to_string_lossy().into_owned())
            .chain(tray_args(config))
            .map(|a| desktop_exec_quote(&a))
            .collect::<Vec<_>>()
            .join(" ");
        format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Incident Timer\n\
             Comment=Reminds you to check for new incidents\n\
             Exec={exec}\n\
             Icon=incident-timer\n\
             Terminal=false\n\
             X-GNOME-Autostart-enabled=true\n"
        )
    }

    /// Quotes one `Exec` argument per the Desktop Entry spec. `Exec` is also a
    /// string value, whose own escaping applies on top: a backslash ends up
    /// written as four.
    pub(super) fn desktop_exec_quote(arg: &str) -> String {
        let plain = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c));
        let quoted = if plain {
            arg.to_owned()
        } else {
            let mut out = String::from("\"");
            for c in arg.chars() {
                if matches!(c, '"' | '`' | '$' | '\\') {
                    out.push('\\');
                }
                out.push(c);
            }
            out.push('"');
            out
        };
        // String-level escaping, then `%` (field codes) doubled.
        quoted.replace('\\', "\\\\").replace('%', "%%")
    }

    /// macOS `LaunchAgent` plist: runs the tray once at login.
    pub fn launch_agent_plist(exe: &Path, config: Option<&Path>) -> String {
        let mut args = String::new();
        for a in std::iter::once(exe.to_string_lossy().into_owned()).chain(tray_args(config)) {
            args.push_str("        <string>");
            args.push_str(&xml_escape(&a));
            args.push_str("</string>\n");
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n\
             <dict>\n    \
                 <key>Label</key>\n    \
                 <string>{LAUNCH_AGENT_LABEL}</string>\n    \
                 <key>ProgramArguments</key>\n    \
                 <array>\n{args}    </array>\n    \
                 <key>RunAtLoad</key>\n    \
                 <true/>\n    \
                 <key>ProcessType</key>\n    \
                 <string>Interactive</string>\n\
             </dict>\n\
             </plist>\n"
        )
    }

    fn xml_escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&apos;"),
                _ => out.push(c),
            }
        }
        out
    }

    /// Command line for the Windows `Run` key value.
    pub fn run_key_command(exe: &Path, config: Option<&Path>) -> String {
        std::iter::once(exe.to_string_lossy().into_owned())
            .chain(tray_args(config))
            .map(|a| windows_quote(&a))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The program a desktop entry written by `desktop_entry` starts.
    pub fn desktop_target(text: &str) -> Option<PathBuf> {
        let exec = text.lines().find_map(|l| l.strip_prefix("Exec="))?;
        // Undo `desktop_exec_quote` in reverse: `%%`, string escapes, quoting.
        let exec = exec.replace("%%", "%");
        let mut unescaped = String::new();
        let mut chars = exec.chars();
        while let Some(c) = chars.next() {
            match (c, c == '\\') {
                (_, true) => match chars.next() {
                    Some('\\') | None => unescaped.push('\\'),
                    Some('s') => unescaped.push(' '),
                    Some(other) => {
                        unescaped.push('\\');
                        unescaped.push(other);
                    }
                },
                _ => unescaped.push(c),
            }
        }
        let Some(quoted) = unescaped.strip_prefix('"') else {
            return unescaped.split(' ').next().map(PathBuf::from);
        };
        let mut arg = String::new();
        let mut chars = quoted.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(PathBuf::from(arg)),
                '\\' => arg.push(chars.next()?),
                _ => arg.push(c),
            }
        }
        None // unterminated quote
    }

    /// The program a plist written by `launch_agent_plist` starts.
    pub fn plist_target(text: &str) -> Option<PathBuf> {
        let args = &text[text.find("<key>ProgramArguments</key>")?..];
        let start = args.find("<string>")? + "<string>".len();
        let end = start + args[start..].find("</string>")?;
        let value = args[start..end]
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        Some(PathBuf::from(value))
    }

    /// The program a `Run` key command from `run_key_command` starts. Paths
    /// can't contain `"`, so the first quoted or space-separated word is it.
    pub fn run_key_target(command: &str) -> Option<PathBuf> {
        let exe = match command.strip_prefix('"') {
            Some(rest) => rest.split('"').next()?,
            None => command.split([' ', '\t']).next()?,
        };
        (!exe.is_empty()).then(|| PathBuf::from(exe))
    }

    /// Whether a `StartupApproved\Run` value (`REG_BINARY`, written by Windows
    /// Settings → Apps → Startup and Task Manager) leaves the entry on: an odd
    /// first byte (e.g. `03`) means switched off, even (`02`, `06`) or no
    /// value means on.
    pub fn startup_approved(data: Option<&[u8]>) -> bool {
        data.and_then(<[u8]>::first).is_none_or(|b| b & 1 == 0)
    }

    /// Quotes one argument so `CommandLineToArgvW` (the MSVC C runtime rules)
    /// reads it back unchanged.
    pub(super) fn windows_quote(arg: &str) -> String {
        if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
            return arg.to_owned();
        }
        let mut out = String::from("\"");
        let mut backslashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    // Backslashes before a quote are doubled, then the quote escaped.
                    out.push_str(&"\\".repeat(backslashes * 2 + 1));
                    out.push('"');
                    backslashes = 0;
                }
                _ => {
                    out.push_str(&"\\".repeat(backslashes));
                    out.push(c);
                    backslashes = 0;
                }
            }
        }
        // Trailing backslashes are doubled so they don't escape the closing quote.
        out.push_str(&"\\".repeat(backslashes * 2));
        out.push('"');
        out
    }
}

/// A start-at-login entry that is a file (Linux `.desktop`, macOS plist).
#[cfg_attr(
    all(windows, not(test)),
    expect(dead_code, reason = "Windows uses the registry")
)]
pub struct FileAutostart {
    /// `None` if the OS reports no suitable directory.
    path: Option<PathBuf>,
    /// `None` if the running executable's path is unknown.
    exe: Option<PathBuf>,
    render: fn(&Path, Option<&Path>) -> String,
    parse: fn(&str) -> Option<PathBuf>,
}

#[cfg_attr(
    all(windows, not(test)),
    expect(dead_code, reason = "Windows uses the registry")
)]
impl FileAutostart {
    fn path(&self) -> Result<&Path> {
        self.path
            .as_deref()
            .ok_or_else(|| anyhow!("no directory for start-at-login entries"))
    }
}

impl Autostart for FileAutostart {
    fn supported(&self) -> bool {
        self.path.is_some()
    }

    fn is_enabled(&self) -> bool {
        self.path.as_ref().is_some_and(|p| p.exists())
    }

    fn target(&self) -> Option<PathBuf> {
        let text = std::fs::read_to_string(self.path.as_ref()?).ok()?;
        (self.parse)(&text)
    }

    fn enable(&mut self, config: Option<&Path>) -> Result<()> {
        let path = self.path()?;
        let exe = self.exe.as_deref().ok_or_else(no_exe)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
        }
        std::fs::write(path, (self.render)(exe, config))
            .with_context(|| format!("cannot write {}", path.display()))
    }

    fn disable(&mut self) -> Result<()> {
        let path = self.path()?;
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("cannot remove {}", path.display()))
            }
            _ => Ok(()),
        }
    }
}

/// The running executable. Without it no entry is written: a bare
/// `incident-timer` might start some other copy found on PATH.
fn current_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

fn no_exe() -> anyhow::Error {
    anyhow!("cannot determine the path of the running program")
}

#[cfg(windows)]
pub use run_key::RunKey as SystemAutostart;

#[cfg(not(windows))]
pub type SystemAutostart = FileAutostart;

/// The current user's real start-at-login entry.
#[cfg(windows)]
pub fn system() -> SystemAutostart {
    run_key::RunKey::new("Incident Timer", current_exe())
}

/// The current user's real start-at-login entry.
#[cfg(target_os = "macos")]
pub fn system() -> SystemAutostart {
    FileAutostart {
        path: dirs::home_dir().map(|h| {
            h.join("Library/LaunchAgents")
                .join(format!("{}.plist", entry::LAUNCH_AGENT_LABEL))
        }),
        exe: current_exe(),
        render: entry::launch_agent_plist,
        parse: entry::plist_target,
    }
}

/// The current user's real start-at-login entry.
#[cfg(all(not(windows), not(target_os = "macos")))]
pub fn system() -> SystemAutostart {
    FileAutostart {
        path: dirs::config_dir().map(|d| d.join("autostart").join("incident-timer.desktop")),
        exe: current_exe(),
        render: entry::desktop_entry,
        parse: entry::desktop_target,
    }
}

#[cfg(windows)]
mod run_key {
    use std::path::{Path, PathBuf};

    use anyhow::{Context, Result};
    use windows_registry::CURRENT_USER;

    use super::entry::{run_key_command, run_key_target, startup_approved};
    use super::{Autostart, no_exe};

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Where Windows records entries switched off in Settings → Apps → Startup.
    const STARTUP_APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    /// A value under `HKCU\…\Run`.
    pub struct RunKey {
        name: String,
        exe: Option<PathBuf>,
    }

    impl RunKey {
        pub fn new(name: &str, exe: Option<PathBuf>) -> Self {
            RunKey {
                name: name.to_owned(),
                exe,
            }
        }

        pub fn value(&self) -> Option<String> {
            CURRENT_USER
                .open(RUN_KEY)
                .and_then(|k| k.get_string(&self.name))
                .ok()
        }

        fn approval(&self) -> Option<Vec<u8>> {
            CURRENT_USER
                .open(STARTUP_APPROVED)
                .and_then(|k| k.get_bytes(&self.name))
                .ok()
        }

        /// Forgets a "switched off" from Windows Settings, so our own toggle
        /// decides again.
        fn clear_approval(&self) -> Result<()> {
            if self.approval().is_none() {
                return Ok(());
            }
            CURRENT_USER
                .create(STARTUP_APPROVED)
                .and_then(|k| k.remove_value(&self.name))
                .with_context(|| format!(r"cannot remove HKCU\{STARTUP_APPROVED}\{}", self.name))
        }
    }

    impl Autostart for RunKey {
        fn supported(&self) -> bool {
            true
        }

        /// On only if the Run value exists and Windows Settings hasn't
        /// switched it off.
        fn is_enabled(&self) -> bool {
            self.value().is_some() && startup_approved(self.approval().as_deref())
        }

        fn target(&self) -> Option<PathBuf> {
            run_key_target(&self.value()?)
        }

        fn enable(&mut self, config: Option<&Path>) -> Result<()> {
            let exe = self.exe.as_deref().ok_or_else(no_exe)?;
            CURRENT_USER
                .create(RUN_KEY)
                .and_then(|k| k.set_string(&self.name, run_key_command(exe, config)))
                .with_context(|| format!(r"cannot write HKCU\{RUN_KEY}\{}", self.name))?;
            self.clear_approval()
        }

        fn disable(&mut self) -> Result<()> {
            self.clear_approval()?;
            if self.value().is_none() {
                return Ok(());
            }
            CURRENT_USER
                .create(RUN_KEY)
                .and_then(|k| k.remove_value(&self.name))
                .with_context(|| format!(r"cannot remove HKCU\{RUN_KEY}\{}", self.name))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Touches the real registry (a test-only value, removed again).
        #[test]
        #[ignore = "writes to HKCU\\…\\Run; run with --include-ignored"]
        fn writes_and_removes_the_run_value() {
            let name = format!("incident-timer-test-{}", std::process::id());
            let exe = PathBuf::from(r"C:\Program Files\Incident Timer\incident-timer.exe");
            let mut key = RunKey::new(&name, Some(exe.clone()));
            assert!(!key.is_enabled());
            key.enable(Some(Path::new(r"C:\cfg dir\config.toml")))
                .unwrap();
            assert_eq!(
                key.value().as_deref(),
                Some(
                    r#""C:\Program Files\Incident Timer\incident-timer.exe" --config "C:\cfg dir\config.toml""#
                )
            );
            assert_eq!(key.target(), Some(exe));

            // Switched off in Windows Settings → Apps → Startup.
            let off = [3u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            CURRENT_USER
                .create(STARTUP_APPROVED)
                .and_then(|k| k.set_bytes(&name, windows_registry::Type::Bytes, &off))
                .unwrap();
            assert!(!key.is_enabled(), "Settings switched it off");
            // Our toggle switches it on again and drops the Settings flag.
            key.enable(None).unwrap();
            assert!(key.is_enabled());
            assert_eq!(key.approval(), None);

            key.disable().unwrap();
            assert!(!key.is_enabled());
            key.disable().unwrap(); // idempotent
        }
    }
}

#[cfg(test)]
mod tests {
    use super::entry::*;
    use super::*;

    #[test]
    fn quotes_desktop_exec_args() {
        assert_eq!(
            desktop_exec_quote("/usr/bin/incident-timer"),
            "/usr/bin/incident-timer"
        );
        assert_eq!(desktop_exec_quote("/home/a b/x"), "\"/home/a b/x\"");
        assert_eq!(desktop_exec_quote("/a$b\"c"), "\"/a\\\\$b\\\\\"c\"");
        assert_eq!(desktop_exec_quote("/50%"), "\"/50%%\"");
        // A literal backslash: Exec quoting doubles it, string escaping again.
        assert_eq!(desktop_exec_quote("/a\\b"), "\"/a\\\\\\\\b\"");
    }

    #[test]
    fn desktop_entry_starts_the_tray() {
        let e = desktop_entry(Path::new("/opt/it/incident-timer"), None);
        assert!(e.contains("\nExec=/opt/it/incident-timer\n"), "{e}");
        // The app icon installed by the .deb/.rpm (hicolor theme).
        assert!(e.contains("\nIcon=incident-timer\n"), "{e}");
        let e = desktop_entry(
            Path::new("/opt/it/incident-timer"),
            Some(Path::new("/home/a b/c.toml")),
        );
        assert!(
            e.contains("\nExec=/opt/it/incident-timer --config \"/home/a b/c.toml\"\n"),
            "{e}"
        );
    }

    #[test]
    fn launch_agent_plist_escapes_arguments() {
        let p = launch_agent_plist(
            Path::new("/Applications/I&T/incident-timer"),
            Some(Path::new("/Users/me/<cfg>.toml")),
        );
        assert!(p.contains("<string>incident-timer.tray</string>"));
        assert!(p.contains(
            "        <string>/Applications/I&amp;T/incident-timer</string>\n        \
             <string>--config</string>\n        \
             <string>/Users/me/&lt;cfg&gt;.toml</string>\n"
        ));
        assert!(p.contains("<key>RunAtLoad</key>\n    <true/>"));
    }

    #[test]
    fn reads_windows_startup_approval() {
        assert!(startup_approved(None));
        assert!(startup_approved(Some(&[])));
        assert!(startup_approved(Some(&[2, 0, 0])));
        assert!(startup_approved(Some(&[6, 0, 0])));
        assert!(!startup_approved(Some(&[3, 0, 0])));
        assert!(!startup_approved(Some(&[7, 0, 0])));
    }

    #[test]
    fn quotes_windows_command_lines() {
        assert_eq!(windows_quote(r"C:\it\it.exe"), r"C:\it\it.exe");
        assert_eq!(
            windows_quote(r"C:\Program Files\x"),
            r#""C:\Program Files\x""#
        );
        assert_eq!(windows_quote(""), r#""""#);
        assert_eq!(windows_quote(r#"a"b"#), r#""a\"b""#);
        assert_eq!(windows_quote(r#"a\"b"#), r#""a\\\"b""#);
        // A trailing backslash must not escape the closing quote.
        assert_eq!(windows_quote(r"C:\my dir\"), r#""C:\my dir\\""#);
        assert_eq!(
            run_key_command(Path::new(r"C:\it.exe"), Some(Path::new(r"D:\c f\c.toml"))),
            r#"C:\it.exe --config "D:\c f\c.toml""#
        );
    }

    fn file_autostart(name: &str) -> (PathBuf, FileAutostart) {
        let dir = std::env::temp_dir().join(format!(
            "incident-timer-test-{}-autostart-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let a = FileAutostart {
            path: Some(dir.join("sub").join("entry")),
            exe: Some(PathBuf::from("/opt/it/incident-timer")),
            render: desktop_entry,
            parse: desktop_target,
        };
        (dir, a)
    }

    #[test]
    fn file_entry_is_written_and_removed() {
        let (dir, mut a) = file_autostart("file");
        assert!(a.supported() && !a.is_enabled());
        assert_eq!(a.target(), None);
        a.enable(None).unwrap();
        assert!(a.is_enabled());
        assert_eq!(a.target(), Some(PathBuf::from("/opt/it/incident-timer")));
        let text = std::fs::read_to_string(dir.join("sub").join("entry")).unwrap();
        assert_eq!(
            text,
            desktop_entry(Path::new("/opt/it/incident-timer"), None)
        );
        a.disable().unwrap();
        assert!(!a.is_enabled());
        a.disable().unwrap(); // idempotent
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The real plist checker; only a temp file is written.
    #[cfg(target_os = "macos")]
    #[test]
    fn launch_agent_plist_passes_plutil() {
        let (dir, _) = file_autostart("plutil");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.plist");
        let text = launch_agent_plist(
            Path::new("/Applications/I&T <x>/incident-timer"),
            Some(Path::new("/Users/me/c f.toml")),
        );
        std::fs::write(&path, text).unwrap();
        let out = std::process::Command::new("plutil")
            .arg("-lint")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_directory_means_unsupported() {
        let mut a = FileAutostart {
            path: None,
            exe: Some(PathBuf::from("x")),
            render: desktop_entry,
            parse: desktop_target,
        };
        assert!(!a.supported() && !a.is_enabled());
        assert!(a.enable(None).is_err());
    }

    #[test]
    fn unknown_exe_writes_no_entry() {
        let (dir, mut a) = file_autostart("no-exe");
        a.exe = None;
        let err = a.enable(None).unwrap_err();
        assert!(
            err.to_string().contains("path of the running program"),
            "{err}"
        );
        assert!(!a.is_enabled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every generator's output reads back to the program it starts.
    #[test]
    fn entries_round_trip_to_their_program() {
        let config = Some(Path::new("/c f/c.toml"));
        for exe in [
            "/usr/bin/incident-timer",
            "/home/a b/it",
            "/odd/$x/\"q\"/50%/b\\s/it",
            "/Apps/I&T <1>/it's",
        ] {
            let exe = Path::new(exe);
            let desktop = desktop_entry(exe, config);
            assert_eq!(desktop_target(&desktop).as_deref(), Some(exe), "{desktop}");
            let plist = launch_agent_plist(exe, config);
            assert_eq!(plist_target(&plist).as_deref(), Some(exe), "{plist}");
        }
        for exe in [r"C:\it\it.exe", r"C:\Program Files\Incident Timer\it.exe"] {
            let exe = Path::new(exe);
            let cmd = run_key_command(exe, config);
            assert_eq!(run_key_target(&cmd).as_deref(), Some(exe), "{cmd}");
        }
        assert_eq!(desktop_target("[Desktop Entry]\nName=x\n"), None);
        assert_eq!(desktop_target("Exec=\"/unterminated"), None);
        assert_eq!(plist_target("<plist/>"), None);
        assert_eq!(run_key_target(""), None);
    }
}
