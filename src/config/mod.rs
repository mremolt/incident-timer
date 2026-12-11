//! The config file: loading, resolving into settings, and editing it in
//! place (`edit`).
//!
//! Layout: shared notification keys at the top, then one `[[preset]]` table
//! per named timer, which may override the shared keys. An old file with a
//! top-level `interval`/`end` reads as a single preset named "Default".

mod edit;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use jiff::{SignedDuration, civil::Time};
use serde::Deserialize;

use crate::schedule::{parse_duration, parse_time_of_day};

pub use edit::{PresetEdit, SharedEdit, write};

pub const DEFAULT_TITLE: &str = "Incident check";
pub const DEFAULT_MESSAGE: &str = "Look for new incidents in the queue.";
/// Name of the preset an old single-timer file is read as.
pub const LEGACY_PRESET: &str = "Default";

/// Contents of the TOML config file. All keys optional.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileConfig {
    /// Old single-timer format, read as the preset [`LEGACY_PRESET`].
    pub interval: Option<String>,
    /// Old single-timer format, see `interval`.
    pub end: Option<String>,
    pub title: Option<String>,
    pub message: Option<String>,
    pub sound: Option<bool>,
    pub persistent: Option<bool>,
    #[serde(default, rename = "preset")]
    pub presets: Vec<FilePreset>,
}

/// One `[[preset]]` table. The notification keys override the shared ones.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilePreset {
    pub name: Option<String>,
    pub interval: Option<String>,
    pub end: Option<String>,
    pub title: Option<String>,
    pub message: Option<String>,
    pub sound: Option<bool>,
    pub persistent: Option<bool>,
}

impl FileConfig {
    /// An old file with a top-level `interval`/`end` and no presets.
    pub fn is_legacy(&self) -> bool {
        self.presets.is_empty() && (self.interval.is_some() || self.end.is_some())
    }

    /// Nothing to run yet (no preset, or an old file missing a key): not an
    /// error, the tray just asks to open the settings.
    pub fn is_incomplete(&self) -> bool {
        self.presets.is_empty() && (self.interval.is_none() || self.end.is_none())
    }

    /// The presets, with an old single-timer file read as one preset.
    pub fn effective_presets(&self) -> Vec<FilePreset> {
        if self.is_legacy() {
            vec![FilePreset {
                name: Some(LEGACY_PRESET.to_owned()),
                interval: self.interval.clone(),
                end: self.end.clone(),
                ..FilePreset::default()
            }]
        } else {
            self.presets.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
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

#[derive(Debug, Clone)]
pub struct Preset {
    pub name: String,
    pub interval: SignedDuration,
    pub end: Time,
    pub notice: Notice,
}

/// A usable config: at least one preset, names unique.
#[derive(Debug)]
pub struct Settings {
    presets: Vec<Preset>,
}

impl Settings {
    pub fn presets(&self) -> &[Preset] {
        &self.presets
    }

    /// The preset called `name`, or the first one if there is none by that
    /// name (e.g. it was renamed or deleted).
    pub fn preset(&self, name: Option<&str>) -> &Preset {
        name.and_then(|n| self.presets.iter().find(|p| p.name == n))
            .or_else(|| self.presets.first())
            .expect("resolve() guarantees at least one preset")
    }
}

/// `~/.config/incident-timer/config.toml` on Linux,
/// `%APPDATA%\incident-timer\config.toml` on Windows,
/// `~/Library/Application Support/incident-timer/config.toml` on macOS.
pub fn default_config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("incident-timer").join("config.toml"))
}

/// Template written on first run: one usable preset, everything else
/// commented out.
pub const TEMPLATE: &str = include_str!("../../config.example.toml");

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

/// Best-effort reading of a config file that doesn't parse as a whole: keeps
/// every `key = value` line that is valid on its own, so one broken line
/// (e.g. `end = 17:00` without quotes) doesn't lose the other settings.
/// Lines below a `[[preset]]` header go to that preset.
pub fn salvage(text: &str) -> FileConfig {
    enum Section {
        Root,
        Preset,
        /// Under some unknown header: dropped.
        Other,
    }
    let mut root = toml::Table::new();
    let mut presets: Vec<toml::Table> = Vec::new();
    let mut section = Section::Root;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            section = if is_preset_header(trimmed) {
                presets.push(toml::Table::new());
                Section::Preset
            } else {
                Section::Other
            };
            continue;
        }
        let Ok(t) = toml::from_str::<toml::Table>(line) else {
            continue;
        };
        match section {
            Section::Root => root.extend(t),
            Section::Preset => {
                if let Some(p) = presets.last_mut() {
                    p.extend(t);
                }
            }
            Section::Other => {}
        }
    }
    let text =
        |t: &toml::Table, key: &str| t.get(key).and_then(toml::Value::as_str).map(str::to_owned);
    let flag = |t: &toml::Table, key: &str| t.get(key).and_then(toml::Value::as_bool);
    FileConfig {
        interval: text(&root, "interval"),
        end: text(&root, "end"),
        title: text(&root, "title"),
        message: text(&root, "message"),
        sound: flag(&root, "sound"),
        persistent: flag(&root, "persistent"),
        presets: presets
            .iter()
            .map(|t| FilePreset {
                name: text(t, "name"),
                interval: text(t, "interval"),
                end: text(t, "end"),
                title: text(t, "title"),
                message: text(t, "message"),
                sound: flag(t, "sound"),
                persistent: flag(t, "persistent"),
            })
            .collect(),
    }
}

/// `[[preset]]`, allowing spaces and a trailing comment.
fn is_preset_header(line: &str) -> bool {
    let compact: String = line
        .split('#')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    compact == "[[preset]]"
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

/// The notification: a preset's own keys, else the shared ones, else the
/// built-in defaults.
pub fn resolve_notice(file: &FileConfig, preset: Option<&FilePreset>) -> Notice {
    let own = |f: fn(&FilePreset) -> Option<&String>| preset.and_then(f);
    let own_flag = |f: fn(&FilePreset) -> Option<bool>| preset.and_then(f);
    Notice {
        title: own(|p| p.title.as_ref())
            .or(file.title.as_ref())
            .map_or(DEFAULT_TITLE, String::as_str)
            .to_owned(),
        message: own(|p| p.message.as_ref())
            .or(file.message.as_ref())
            .map_or(DEFAULT_MESSAGE, String::as_str)
            .to_owned(),
        sound: own_flag(|p| p.sound).or(file.sound).unwrap_or(true),
        persistent: own_flag(|p| p.persistent)
            .or(file.persistent)
            .unwrap_or(true),
    }
}

pub fn resolve(file: &FileConfig, config_path: &str) -> Result<Settings> {
    if file.presets.is_empty() {
        let mut missing = Vec::new();
        if file.interval.is_none() {
            missing.push("  - interval, e.g.  interval = \"15m\"");
        }
        if file.end.is_none() {
            missing.push("  - end time, e.g.  end = \"17:00\"");
        }
        if missing.len() == 2 {
            bail!(
                "no presets: add one in Settings…, or a [[preset]] table with name, \
                 interval and end\n(config file: {config_path})"
            );
        }
        if !missing.is_empty() {
            bail!(
                "required settings missing:\n{}\n(config file: {config_path})",
                missing.join("\n")
            );
        }
    } else if file.interval.is_some() || file.end.is_some() {
        bail!(
            "a top-level interval/end is from the old single-timer format; \
             move it into a [[preset]] table\n(config file: {config_path})"
        );
    }

    let mut seen = HashSet::new();
    let presets = file
        .effective_presets()
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let name = p.name.as_deref().map(str::trim).unwrap_or_default();
            if name.is_empty() {
                bail!("preset {} has no name", i + 1);
            }
            if !seen.insert(name.to_owned()) {
                bail!("preset name \"{name}\" is used twice");
            }
            let (Some(interval), Some(end)) = (&p.interval, &p.end) else {
                bail!("preset \"{name}\": interval and end are required");
            };
            Ok(Preset {
                name: name.to_owned(),
                interval: parse_duration(interval).with_context(|| format!("preset \"{name}\""))?,
                end: parse_time_of_day(end).with_context(|| format!("preset \"{name}\""))?,
                notice: resolve_notice(file, Some(p)),
            })
        })
        .collect::<Result<Vec<_>>>()
        .with_context(|| format!("config file: {config_path}"))?;
    Ok(Settings { presets })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(toml_text: &str) -> FileConfig {
        toml::from_str(toml_text).unwrap()
    }

    const TWO: &str = "title = \"Shared\"\nsound = false\n\n\
        [[preset]]\nname = \"Early\"\ninterval = \"10m\"\nend = \"14:00\"\n\n\
        [[preset]]\nname = \"Late\"\ninterval = \"20m\"\nend = \"22:00\"\n\
        title = \"Own\"\nsound = true\n";

    #[test]
    fn presets_share_and_override_the_notification() {
        let s = resolve(&file(TWO), "x").unwrap();
        let names: Vec<_> = s.presets().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Early", "Late"]);
        let early = s.preset(Some("Early"));
        assert_eq!(early.interval, SignedDuration::from_mins(10));
        assert_eq!(early.end, jiff::civil::time(14, 0, 0, 0));
        assert_eq!(early.notice.title, "Shared");
        assert_eq!(early.notice.message, DEFAULT_MESSAGE);
        assert!(!early.notice.sound && early.notice.persistent);
        let late = s.preset(Some("Late"));
        assert_eq!(late.notice.title, "Own");
        assert!(late.notice.sound);
    }

    #[test]
    fn unknown_preset_name_falls_back_to_the_first() {
        let s = resolve(&file(TWO), "x").unwrap();
        assert_eq!(s.preset(Some("Gone")).name, "Early");
        assert_eq!(s.preset(None).name, "Early");
    }

    #[test]
    fn old_single_timer_file_reads_as_preset_default() {
        let f = file("interval = \"5m\"\nend = \"06:00\"\ntitle = \"T\"\npersistent = false");
        assert!(f.is_legacy() && !f.is_incomplete());
        let s = resolve(&f, "x").unwrap();
        let [p] = s.presets() else {
            panic!("one preset expected")
        };
        assert_eq!(p.name, LEGACY_PRESET);
        assert_eq!(p.interval, SignedDuration::from_mins(5));
        assert_eq!(p.notice.title, "T");
        assert!(p.notice.sound && !p.notice.persistent);
    }

    #[test]
    fn missing_required_settings_error() {
        let f = FileConfig::default();
        assert!(f.is_incomplete());
        let msg = resolve(&f, "/cfg").unwrap_err().to_string();
        assert!(msg.contains("no presets") && msg.contains("/cfg"), "{msg}");

        let f = file("end = \"17:00\"");
        assert!(f.is_incomplete());
        let msg = resolve(&f, "x").unwrap_err().to_string();
        assert!(msg.contains("interval") && !msg.contains("end time"));
    }

    #[test]
    fn invalid_presets_are_rejected() {
        let err = |text: &str| format!("{:#}", resolve(&file(text), "/cfg").unwrap_err());
        let p = |name: &str, interval: &str| {
            format!("[[preset]]\nname = \"{name}\"\ninterval = \"{interval}\"\nend = \"17:00\"\n")
        };
        assert!(err(&p("  ", "5m")).contains("no name"));
        let twice = err(&format!("{}{}", p("A", "5m"), p("A", "6m")));
        assert!(twice.contains("\"A\" is used twice"), "{twice}");
        let bad = err(&p("B", "5x"));
        assert!(
            bad.contains("preset \"B\"") && bad.contains("/cfg"),
            "{bad}"
        );
        let incomplete = err("[[preset]]\nname = \"C\"\n");
        assert!(
            incomplete.contains("\"C\": interval and end"),
            "{incomplete}"
        );
        let mixed = err(&format!("interval = \"5m\"\n{}", p("D", "5m")));
        assert!(mixed.contains("old single-timer format"), "{mixed}");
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
    fn salvage_keeps_valid_lines() {
        let f = salvage(
            "# comment\ntitle = \"T\"\nsound = false\nbogus = 1\n\
             [[ preset ]] # first\nname = \"A\"\ninterval = \"20m\"\nend = 17:00\n\
             [other]\nname = \"ignored\"\n\
             [[preset]]\nname = \"B\"\nsound = true\n",
        );
        assert_eq!(f.title.as_deref(), Some("T"));
        assert_eq!(f.sound, Some(false));
        assert_eq!(f.persistent, None);
        assert_eq!(f.presets.len(), 2);
        let a = &f.presets[0];
        assert_eq!(a.name.as_deref(), Some("A"));
        assert_eq!(a.interval.as_deref(), Some("20m"));
        assert_eq!(a.end, None);
        assert_eq!(f.presets[1].sound, Some(true));
    }

    #[test]
    fn salvage_reads_an_old_file() {
        let f = salvage("interval = \"20m\"\nend = 17:00\n");
        assert_eq!(f.interval.as_deref(), Some("20m"));
        assert_eq!(f.end, None);
        assert_eq!(f.presets, []);
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(toml::from_str::<FileConfig>("intervall = \"5m\"").is_err());
        assert!(toml::from_str::<FileConfig>("[[preset]]\nnmae = \"A\"").is_err());
    }

    #[test]
    fn template_works_out_of_the_box() {
        let f: FileConfig = toml::from_str(TEMPLATE).unwrap();
        let s = resolve(&f, "x").unwrap();
        let [p] = s.presets() else {
            panic!("one preset expected")
        };
        assert_eq!(p.name, "Default");
        assert_eq!(p.interval, SignedDuration::from_mins(15));
        assert_eq!(p.end, jiff::civil::time(18, 0, 0, 0));
        assert_eq!(p.notice, resolve_notice(&FileConfig::default(), None));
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

    #[test]
    fn missing_default_file_is_ok_but_explicit_is_not() {
        let p = Path::new("/nonexistent/incident-timer/config.toml");
        assert!(load(p, false).is_ok());
        assert!(load(p, true).is_err());
    }
}
