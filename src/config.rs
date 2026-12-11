//! Settings resolution: command-line flags override the config file.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use jiff::{SignedDuration, civil::Time};
use serde::Deserialize;

use crate::schedule::{parse_duration, parse_time_of_day};

pub const DEFAULT_TITLE: &str = "Incident check";
pub const DEFAULT_MESSAGE: &str = "Look for new incidents in the queue.";

/// Contents of the optional TOML config file. All keys optional.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileConfig {
    pub interval: Option<String>,
    pub end: Option<String>,
    pub title: Option<String>,
    pub message: Option<String>,
    pub sound: Option<bool>,
    pub persistent: Option<bool>,
}

/// Values given on the command line.
#[derive(Debug, Default)]
pub struct Overrides {
    pub interval: Option<String>,
    pub end: Option<String>,
    pub title: Option<String>,
    pub message: Option<String>,
    pub no_sound: bool,
    pub no_persistent: bool,
}

#[derive(Debug, Clone)]
pub struct Notice {
    pub title: String,
    pub message: String,
    pub sound: bool,
    /// Stay on screen until dismissed (critical urgency).
    pub persistent: bool,
}

impl Notice {
    /// The last reminder, sent at the end time: same text and behaviour as a
    /// regular reminder, plus a note that the timer has stopped.
    pub fn final_reminder(&self, end: &str) -> Notice {
        Notice {
            title: format!("{} (last reminder)", self.title),
            message: format!("{}\nEnd time {end} reached, timer stopped.", self.message),
            sound: self.sound,
            persistent: self.persistent,
        }
    }
}

#[derive(Debug)]
pub struct Settings {
    pub interval: SignedDuration,
    pub end: Time,
    pub notice: Notice,
}

/// `~/.config/incident-timer/config.toml` on Linux,
/// `%APPDATA%\incident-timer\config.toml` on Windows,
/// `~/Library/Application Support/incident-timer/config.toml` on macOS.
pub fn default_config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("incident-timer").join("config.toml"))
}

/// Commented-out template written on first run.
pub const TEMPLATE: &str = include_str!("../config.example.toml");

/// Writes the template to `path` if no file exists there yet.
/// Returns `true` if the file was created.
pub fn create_if_missing(path: &Path) -> Result<bool> {
    if path.exists() {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("cannot create config directory {}", dir.display()))?;
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut f) => {
            use std::io::Write;
            f.write_all(TEMPLATE.as_bytes())
                .with_context(|| format!("cannot write config file {}", path.display()))?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e).with_context(|| format!("cannot create config file {}", path.display())),
    }
}

/// Rewrites `key = value` lines in config text while keeping comments and
/// layout. An existing (or commented-out) line for the key is replaced in
/// place, otherwise the line is appended. `None` comments an active line out,
/// so the built-in default applies again.
pub fn set_keys(text: &str, entries: &[(&str, Option<toml::Value>)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for (key, value) in entries {
        let active = lines.iter().position(|l| key_of(l, false) == Some(key));
        let commented = lines.iter().position(|l| key_of(l, true) == Some(key));
        match (value, active, commented) {
            (Some(v), Some(i), _) | (Some(v), None, Some(i)) => lines[i] = format!("{key} = {v}"),
            (Some(v), None, None) => lines.push(format!("{key} = {v}")),
            (None, Some(i), _) => lines[i] = format!("# {}", lines[i].trim_start()),
            (None, None, _) => {}
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// The key of a `key = ...` line; with `commented`, of a `# key = ...` line.
fn key_of(line: &str, commented: bool) -> Option<&str> {
    let mut l = line.trim_start();
    if commented {
        l = l.strip_prefix('#')?.trim_start();
    } else if l.starts_with('#') {
        return None;
    }
    let end = l.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))?;
    let (key, rest) = l.split_at(end);
    (!key.is_empty() && rest.trim_start().starts_with('=')).then_some(key)
}

/// Updates keys in the config file (creating it from the template if needed).
pub fn write_keys(path: &Path, entries: &[(&str, Option<toml::Value>)]) -> Result<()> {
    create_if_missing(path)?;
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read config file {}", path.display()))?;
    let updated = set_keys(&text, entries);
    toml::from_str::<FileConfig>(&updated).with_context(|| {
        format!(
            "cannot update {}: it contains something only a text editor can fix \
             (e.g. a multi-line value); use \"Open config file\"",
            path.display()
        )
    })?;
    // Write a temp file and rename it over the original, so a crash can't
    // leave a half-written config. Keep the original's permissions.
    let permissions = std::fs::metadata(path)
        .with_context(|| format!("cannot read config file {}", path.display()))?
        .permissions();
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, updated)
        .and_then(|()| std::fs::set_permissions(&tmp, permissions))
        .and_then(|()| std::fs::rename(&tmp, path))
        .with_context(|| format!("cannot write config file {}", path.display()))
}

/// Best-effort reading of a config file that doesn't parse as a whole: keeps
/// every `key = value` line that is valid on its own, so one broken line
/// (e.g. `end = 17:00` without quotes) doesn't lose the other settings.
pub fn salvage(text: &str) -> FileConfig {
    let mut table = toml::Table::new();
    for line in text.lines() {
        if let Ok(t) = toml::from_str::<toml::Table>(line) {
            table.extend(t);
        }
    }
    let text = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    let flag = |key: &str| table.get(key).and_then(toml::Value::as_bool);
    FileConfig {
        interval: text("interval"),
        end: text("end"),
        title: text("title"),
        message: text("message"),
        sound: flag("sound"),
        persistent: flag("persistent"),
    }
}

/// Loads the config file. A missing file is fine unless it was named explicitly.
pub fn load(path: &Path, explicit: bool) -> Result<FileConfig> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            toml::from_str(&text).with_context(|| format!("invalid config file {}", path.display()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !explicit => {
            Ok(FileConfig::default())
        }
        Err(e) => Err(e).with_context(|| format!("cannot read config file {}", path.display())),
    }
}

pub fn resolve_notice(cli: &Overrides, file: &FileConfig) -> Notice {
    Notice {
        title: pick(cli.title.as_deref(), file.title.as_deref())
            .unwrap_or(DEFAULT_TITLE)
            .to_owned(),
        message: pick(cli.message.as_deref(), file.message.as_deref())
            .unwrap_or(DEFAULT_MESSAGE)
            .to_owned(),
        sound: !cli.no_sound && file.sound.unwrap_or(true),
        persistent: !cli.no_persistent && file.persistent.unwrap_or(true),
    }
}

pub fn resolve(cli: &Overrides, file: &FileConfig, config_path: &str) -> Result<Settings> {
    let interval = pick(cli.interval.as_deref(), file.interval.as_deref());
    let end = pick(cli.end.as_deref(), file.end.as_deref());

    let mut missing = Vec::new();
    if interval.is_none() {
        missing.push("  - interval: pass --interval 15m, or set  interval = \"15m\"");
    }
    if end.is_none() {
        missing.push("  - end time: pass --end 17:00, or set  end = \"17:00\"");
    }
    let (Some(interval), Some(end)) = (interval, end) else {
        bail!(
            "required settings missing:\n{}\n(config file: {config_path})",
            missing.join("\n")
        );
    };

    Ok(Settings {
        interval: parse_duration(interval)?,
        end: parse_time_of_day(end)?,
        notice: resolve_notice(cli, file),
    })
}

/// Command-line value if given, else the config file value.
fn pick<'a>(cli: Option<&'a str>, file: Option<&'a str>) -> Option<&'a str> {
    cli.or(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(toml_text: &str) -> FileConfig {
        toml::from_str(toml_text).unwrap()
    }

    #[test]
    fn flags_override_file() {
        let f = file("interval = \"30m\"\nend = \"16:00\"\ntitle = \"From file\"\nsound = true");
        let cli = Overrides {
            interval: Some("10m".into()),
            no_sound: true,
            ..Default::default()
        };
        let s = resolve(&cli, &f, "x").unwrap();
        assert_eq!(s.interval, SignedDuration::from_mins(10));
        assert_eq!(s.end, jiff::civil::time(16, 0, 0, 0));
        assert_eq!(s.notice.title, "From file");
        assert_eq!(s.notice.message, DEFAULT_MESSAGE);
        assert!(!s.notice.sound);
    }

    #[test]
    fn file_alone_is_enough() {
        let s = resolve(
            &Overrides::default(),
            &file("interval = \"5m\"\nend = \"06:00\""),
            "x",
        )
        .unwrap();
        assert_eq!(s.interval, SignedDuration::from_mins(5));
        assert!(s.notice.sound);
        assert!(s.notice.persistent);
    }

    #[test]
    fn persistent_can_be_disabled_by_flag_or_file() {
        let req = "interval = \"5m\"\nend = \"06:00\"";
        let off = file(&format!("{req}\npersistent = false"));
        assert!(
            !resolve(&Overrides::default(), &off, "x")
                .unwrap()
                .notice
                .persistent
        );
        let cli = Overrides {
            no_persistent: true,
            ..Default::default()
        };
        assert!(!resolve(&cli, &file(req), "x").unwrap().notice.persistent);
    }

    #[test]
    fn missing_required_settings_error() {
        let err = resolve(&Overrides::default(), &FileConfig::default(), "/cfg").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("interval") && msg.contains("end time") && msg.contains("/cfg"));

        let cli = Overrides {
            end: Some("17:00".into()),
            ..Default::default()
        };
        let msg = resolve(&cli, &FileConfig::default(), "x")
            .unwrap_err()
            .to_string();
        assert!(msg.contains("interval") && !msg.contains("end time"));
    }

    #[test]
    fn final_reminder_keeps_text_and_behaviour() {
        let n = Notice {
            title: "T".into(),
            message: "M".into(),
            sound: false,
            persistent: true,
        };
        let f = n.final_reminder("17:00");
        assert_eq!(f.title, "T (last reminder)");
        assert!(f.message.starts_with("M\n") && f.message.contains("17:00"));
        assert!(!f.sound && f.persistent);
    }

    #[test]
    fn set_keys_preserves_comments_and_layout() {
        let text =
            "# Interval:\n# interval = \"15m\"\n\n# end = \"17:00\"\ntitle = \"Old\"\n# trailing\n";
        let out = set_keys(
            text,
            &[
                ("interval", Some(toml::Value::String("10m".into()))),
                ("title", None),
                ("sound", Some(toml::Value::Boolean(false))),
            ],
        );
        assert_eq!(
            out,
            "# Interval:\ninterval = \"10m\"\n\n# end = \"17:00\"\n# title = \"Old\"\n# trailing\nsound = false\n"
        );
    }

    #[test]
    fn set_keys_on_template_roundtrips() {
        let out = set_keys(
            TEMPLATE,
            &[
                ("interval", Some(toml::Value::String("20m".into()))),
                ("end", Some(toml::Value::String("16:30".into()))),
                (
                    "message",
                    Some(toml::Value::String("Quote \" and \\ ok".into())),
                ),
                ("persistent", Some(toml::Value::Boolean(false))),
            ],
        );
        let f: FileConfig = toml::from_str(&out).unwrap();
        assert_eq!(f.interval.as_deref(), Some("20m"));
        assert_eq!(f.end.as_deref(), Some("16:30"));
        assert_eq!(f.message.as_deref(), Some("Quote \" and \\ ok"));
        assert_eq!(f.persistent, Some(false));
        assert_eq!(f.title, None);
        // Explanatory comments survive.
        assert!(out.contains("# Reminder interval"));
        // Setting the same key again doesn't duplicate it.
        let again = set_keys(
            &out,
            &[("interval", Some(toml::Value::String("5m".into())))],
        );
        assert_eq!(again.matches("interval =").count(), 1);
    }

    #[test]
    fn salvage_keeps_valid_lines() {
        let f = salvage(
            "# comment\ninterval = \"20m\"\nend = 17:00\ntitle = \"T\"\nsound = false\nbogus = 1\n",
        );
        assert_eq!(f.interval.as_deref(), Some("20m"));
        assert_eq!(f.end, None);
        assert_eq!(f.title.as_deref(), Some("T"));
        assert_eq!(f.sound, Some(false));
        assert_eq!(f.persistent, None);
    }

    #[test]
    fn saving_repairs_a_broken_line() {
        let fixed = set_keys(
            "interval = \"20m\"\nend = 17:00\n",
            &[("end", Some(toml::Value::String("17:00".into())))],
        );
        let f: FileConfig = toml::from_str(&fixed).unwrap();
        assert_eq!(f.end.as_deref(), Some("17:00"));
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(toml::from_str::<FileConfig>("intervall = \"5m\"").is_err());
    }

    #[test]
    fn template_parses_and_requires_interval_and_end() {
        let f: FileConfig = toml::from_str(TEMPLATE).unwrap();
        assert!(f.interval.is_none() && f.end.is_none());
        assert!(resolve(&Overrides::default(), &f, "x").is_err());
    }

    #[test]
    fn creates_config_once() {
        let dir = std::env::temp_dir().join(format!("incident-timer-test-{}", std::process::id()));
        let path = dir.join("sub").join("config.toml");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(create_if_missing(&path).unwrap());
        std::fs::write(&path, "interval = \"5m\"").unwrap();
        assert!(!create_if_missing(&path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "interval = \"5m\"");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A fresh directory per test (tests run in parallel in one process).
    fn test_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("incident-timer-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_keys_refuses_to_break_multiline_values() {
        let dir = test_dir("multiline");
        let path = dir.join("config.toml");
        let original = "message = \"\"\"\nline one\nline two\"\"\"\n";
        std::fs::write(&path, original).unwrap();
        let err =
            write_keys(&path, &[("message", Some(toml::Value::String("x".into())))]).unwrap_err();
        assert!(format!("{err:#}").contains("text editor"), "{err:#}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn write_keys_keeps_file_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir("perms");
        let path = dir.join("config.toml");
        std::fs::write(&path, "interval = \"5m\"\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        write_keys(&path, &[("end", Some(toml::Value::String("17:00".into())))]).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_default_file_is_ok_but_explicit_is_not() {
        let p = Path::new("/nonexistent/incident-timer/config.toml");
        assert!(load(p, false).is_ok());
        assert!(load(p, true).is_err());
    }
}
