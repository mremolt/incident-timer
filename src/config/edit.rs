//! Writing the config file from the settings window while keeping comments
//! and layout.
//!
//! - Shared keys at the top: line-based, so a value replaces the template's
//!   commented-out line in place (`set_keys`).
//! - `[[preset]]` tables: `toml_edit`, so comments inside a preset stay with
//!   it when presets are reordered, renamed or deleted.

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

use super::{FileConfig, TEMPLATE, create_if_missing, resolve};

/// The shared notification keys. `None` comments a key out (built-in default).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedEdit {
    pub title: Option<String>,
    pub message: Option<String>,
    pub sound: bool,
    pub persistent: bool,
}

/// One preset as the settings window has it. `None` overrides are removed
/// (the shared value applies).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PresetEdit {
    /// Index of the `[[preset]]` table it was loaded from, so that table's
    /// comments are kept; `None` for a new preset or one read from an old
    /// single-timer file.
    pub origin: Option<usize>,
    pub name: String,
    pub interval: String,
    pub end: String,
    pub title: Option<String>,
    pub message: Option<String>,
    pub sound: Option<bool>,
    pub persistent: Option<bool>,
}

const UNEDITABLE: &str = "it contains something only a text editor can fix \
     (e.g. a multi-line value); use \"Open config file\"";

/// Writes the settings to the config file (creating it from the template if
/// needed). An old single-timer file is converted to the preset format.
pub fn write(path: &Path, shared: &SharedEdit, presets: &[PresetEdit]) -> Result<()> {
    create_if_missing(path)?;
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read config file {}", path.display()))?;
    let updated = apply(&text, shared, presets)
        .and_then(|updated| {
            let parsed: FileConfig = toml::from_str(&updated).map_err(|_| anyhow!(UNEDITABLE))?;
            resolve(&parsed, &path.display().to_string())?;
            Ok(updated)
        })
        .with_context(|| format!("cannot update {}", path.display()))?;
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

/// The new file text.
fn apply(text: &str, shared: &SharedEdit, presets: &[PresetEdit]) -> Result<String> {
    let (root, rest) = split_root(text);
    let string = |v: &Option<String>| v.as_deref().map(|s| toml::Value::String(s.to_owned()));
    let root = set_keys(
        root,
        &[
            ("title", string(&shared.title)),
            ("message", string(&shared.message)),
            ("sound", Some(toml::Value::Boolean(shared.sound))),
            ("persistent", Some(toml::Value::Boolean(shared.persistent))),
        ],
    );
    // The old single-timer keys now live in a preset.
    let root = remove_keys(&root, &["interval", "end"]);

    // A broken preset section (e.g. `end = 17:00`) is rewritten from the
    // form; only a broken top part needs a text editor.
    let mut doc: DocumentMut = format!("{root}{rest}")
        .parse()
        .or_else(|_| root.parse())
        .map_err(|_| anyhow!(UNEDITABLE))?;
    let old = doc
        .remove("preset")
        .and_then(|item| item.into_array_of_tables().ok())
        .unwrap_or_default();
    let tables = preset_tables(&old, presets);
    if !tables.is_empty() {
        let mut aot = ArrayOfTables::new();
        for t in tables {
            aot.push(t);
        }
        doc.insert("preset", Item::ArrayOfTables(aot));
    }
    Ok(doc.to_string())
}

fn preset_tables(old: &ArrayOfTables, presets: &[PresetEdit]) -> Vec<Table> {
    let mut tables: Vec<Table> = presets
        .iter()
        .map(|p| {
            let mut t = p
                .origin
                .and_then(|i| old.get(i))
                .cloned()
                .unwrap_or_else(|| {
                    let mut t = Table::new();
                    t.decor_mut().set_prefix("\n");
                    t
                });
            // Written in list order, not where they were in the file.
            t.set_position(None);
            t["name"] = value(p.name.trim());
            t["interval"] = value(p.interval.trim());
            t["end"] = value(p.end.trim());
            set_or_remove(&mut t, "title", p.title.as_deref().map(value));
            set_or_remove(&mut t, "message", p.message.as_deref().map(value));
            set_or_remove(&mut t, "sound", p.sound.map(value));
            set_or_remove(&mut t, "persistent", p.persistent.map(value));
            t
        })
        .collect();

    // Comments above the first `[[preset]]` can't be told apart from the
    // file's trailing top comments (e.g. the template's explanation), so
    // they stay on top, above whichever preset is first now.
    let head = old.get(0).map_or_else(
        || format!("\n{}", presets_comment()),
        |t| decor_prefix(t).to_owned(),
    );
    let old_first = presets.iter().position(|p| p.origin == Some(0));
    if let Some(i) = old_first
        && i != 0
    {
        tables[i].decor_mut().set_prefix("\n");
    }
    if let Some(first) = tables.first_mut() {
        let own = if old_first == Some(0) {
            String::new()
        } else {
            decor_prefix(first).trim_start_matches('\n').to_owned()
        };
        first.decor_mut().set_prefix(format!("{head}{own}"));
    }
    tables
}

fn decor_prefix(t: &Table) -> &str {
    t.decor()
        .prefix()
        .and_then(|p| p.as_str())
        .unwrap_or_default()
}

fn set_or_remove(t: &mut Table, key: &str, v: Option<Item>) {
    match v {
        Some(v) => t[key] = v,
        None => {
            t.remove(key);
        }
    }
}

/// The template's explanation of presets, put above the first preset when a
/// file gets its first one (e.g. an old file being converted).
fn presets_comment() -> &'static str {
    let start = TEMPLATE.find("# Presets:").unwrap_or(0);
    let end = TEMPLATE.find("\n[[preset]]").map_or(start, |i| i + 1);
    TEMPLATE.get(start..end).unwrap_or_default()
}

/// Splits the text before the first table header (`[...]` line).
fn split_root(text: &str) -> (&str, &str) {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            return text.split_at(offset);
        }
        offset += line.len();
    }
    (text, "")
}

/// Rewrites `key = value` lines in config text while keeping comments and
/// layout. An existing (or commented-out) line for the key is replaced in
/// place, otherwise the line goes after the last active one (not below
/// trailing comments, which may describe what follows). `None` comments an
/// active line out, so the built-in default applies again.
fn set_keys(text: &str, entries: &[(&str, Option<toml::Value>)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for (key, value) in entries {
        let active = lines.iter().position(|l| key_of(l, false) == Some(key));
        let commented = lines.iter().position(|l| key_of(l, true) == Some(key));
        match (value, active, commented) {
            (Some(v), Some(i), _) | (Some(v), None, Some(i)) => lines[i] = format!("{key} = {v}"),
            (Some(v), None, None) => {
                let after = lines.iter().rposition(|l| key_of(l, false).is_some());
                let at = after.map_or(lines.len(), |i| i + 1);
                lines.insert(at, format!("{key} = {v}"));
            }
            (None, Some(i), _) => lines[i] = format!("# {}", lines[i].trim_start()),
            (None, None, _) => {}
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Drops the active `key = ...` lines of `keys`, with the comment lines
/// directly above them (which describe them), and a blank line left over.
fn remove_keys(text: &str, keys: &[&str]) -> String {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let blank = |l: &str| l.trim().is_empty();
    while let Some(i) = lines
        .iter()
        .position(|l| key_of(l, false).is_some_and(|k| keys.contains(&k)))
    {
        let mut start = i;
        while start > 0 && lines[start - 1].trim_start().starts_with('#') {
            start -= 1;
        }
        let mut end = i + 1;
        // Blank on both sides: keep one.
        if start > 0 && lines.get(end).is_some_and(|l| blank(l)) && blank(lines[start - 1]) {
            end += 1;
        }
        lines.drain(start..end);
    }
    lines.concat()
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::config::{FilePreset, LEGACY_PRESET};

    fn shared() -> SharedEdit {
        SharedEdit {
            title: None,
            message: None,
            sound: true,
            persistent: true,
        }
    }

    fn preset(origin: Option<usize>, name: &str, interval: &str, end: &str) -> PresetEdit {
        PresetEdit {
            origin,
            name: name.into(),
            interval: interval.into(),
            end: end.into(),
            ..PresetEdit::default()
        }
    }

    fn parse(text: &str) -> FileConfig {
        toml::from_str(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn names(f: &FileConfig) -> Vec<&str> {
        f.presets.iter().filter_map(|p| p.name.as_deref()).collect()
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
            "# Interval:\ninterval = \"10m\"\nsound = false\n\n# end = \"17:00\"\n# title = \"Old\"\n# trailing\n"
        );
    }

    #[test]
    fn edits_the_template_in_place() {
        let s = SharedEdit {
            title: Some("Quote \" and \\ ok".into()),
            persistent: false,
            ..shared()
        };
        let out = apply(
            TEMPLATE,
            &s,
            &[
                preset(Some(0), "Early", "10m", "14:00"),
                preset(None, "Late", "20m", "22:00"),
            ],
        )
        .unwrap();
        let f = parse(&out);
        assert_eq!(f.title.as_deref(), Some("Quote \" and \\ ok"));
        assert_eq!((f.sound, f.persistent), (Some(true), Some(false)));
        assert_eq!(names(&f), ["Early", "Late"]);
        assert_eq!(f.presets[1].end.as_deref(), Some("22:00"));
        // In place of the commented-out line; explanations survive.
        assert!(out.contains("# Notification text, shared by all presets.\ntitle = "));
        assert!(out.contains("# Presets: one [[preset]] table each"));
        assert_eq!(out.matches("title =").count(), 1);
        // Saving the same again changes nothing.
        let again = apply(
            &out,
            &s,
            &[
                preset(Some(0), "Early", "10m", "14:00"),
                preset(Some(1), "Late", "20m", "22:00"),
            ],
        )
        .unwrap();
        assert_eq!(again, out);
    }

    #[test]
    fn converts_an_old_single_timer_file() {
        let old = "# My settings\n# Interval:\ninterval = \"5m\"\nend = \"06:00\"\ntitle = \"T\"\n";
        let f = parse(old);
        let [p] = f.effective_presets().try_into().unwrap();
        assert_eq!(p.name.as_deref(), Some(LEGACY_PRESET));
        let out = apply(
            old,
            &SharedEdit {
                title: f.title.clone(),
                ..shared()
            },
            &[preset(None, "Night", "5m", "06:00")],
        )
        .unwrap();
        let f = parse(&out);
        assert!(!f.is_legacy());
        assert_eq!((&f.interval, &f.end), (&None, &None));
        assert_eq!(names(&f), ["Night"]);
        // The old keys' own comments go with them.
        assert!(out.starts_with("title = \"T\"\n"), "{out}");
        assert!(out.contains("\n# Presets:"), "{out}");
    }

    const COMMENTED: &str = "# Top\nsound = true\n\n# Above the presets\n\
        [[preset]] # first\nname = \"A\"\ninterval = \"5m\"\nend = \"10:00\"\n\n\
        # B is for nights\n[[preset]]\nname = \"B\"\n# louder\nsound = true\ninterval = \"9m\"\nend = \"04:00\"\n\
        # end of file\n";

    #[test]
    fn reordering_keeps_each_presets_comments() {
        let mut b = preset(Some(1), "B2", "9m", "04:00");
        b.sound = Some(true);
        let out = apply(
            COMMENTED,
            &shared(),
            &[b, preset(Some(0), "A", "5m", "10:00")],
        )
        .unwrap();
        let f = parse(&out);
        assert_eq!(names(&f), ["B2", "A"]);
        // The file's comments stay on top, B's go with B (now first).
        let top = out.find("# Above the presets").unwrap();
        let nights = out.find("# B is for nights").unwrap();
        let b2 = out.find("name = \"B2\"").unwrap();
        let a = out.find("name = \"A\"").unwrap();
        assert!(top < nights && nights < b2 && b2 < a, "{out}");
        assert!(out.contains("# louder\nsound = true"), "{out}");
        assert!(out.trim_end().ends_with("# end of file"), "{out}");
    }

    #[test]
    fn sets_and_removes_overrides() {
        let mut a = preset(Some(0), "A", "5m", "10:00");
        a.title = Some("Own".into());
        a.persistent = Some(false);
        let b = preset(Some(1), "B", "9m", "04:00"); // sound override removed
        let out = apply(COMMENTED, &shared(), &[a, b]).unwrap();
        let f = parse(&out);
        assert_eq!(
            f.presets[0],
            FilePreset {
                name: Some("A".into()),
                interval: Some("5m".into()),
                end: Some("10:00".into()),
                title: Some("Own".into()),
                persistent: Some(false),
                ..FilePreset::default()
            }
        );
        assert_eq!(f.presets[1].sound, None);
    }

    #[test]
    fn deletes_a_preset() {
        let out = apply(COMMENTED, &shared(), &[preset(Some(1), "B", "9m", "04:00")]).unwrap();
        let f = parse(&out);
        assert_eq!(names(&f), ["B"]);
        assert!(out.contains("# Above the presets"), "{out}");
    }

    #[test]
    fn rewrites_a_broken_preset_section() {
        let broken = "sound = true\n[[preset]]\nname = \"A\"\ninterval = \"5m\"\nend = 10:00\n";
        let out = apply(broken, &shared(), &[preset(Some(0), "A", "5m", "10:00")]).unwrap();
        assert_eq!(parse(&out).presets[0].end.as_deref(), Some("10:00"));
    }

    /// A fresh directory per test (tests run in parallel in one process).
    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "incident-timer-test-{}-edit-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_refuses_to_break_multiline_values() {
        let dir = test_dir("multiline");
        let path = dir.join("config.toml");
        let original = "message = \"\"\"\nline one\nline two\"\"\"\n";
        std::fs::write(&path, original).unwrap();
        let err = write(&path, &shared(), &[preset(None, "A", "5m", "10:00")]).unwrap_err();
        assert!(format!("{err:#}").contains("text editor"), "{err:#}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_refuses_an_unusable_config() {
        let dir = test_dir("unusable");
        let path = dir.join("config.toml");
        let presets = [
            preset(None, "A", "5m", "10:00"),
            preset(None, "A", "6m", "11:00"),
        ];
        let err = write(&path, &shared(), &presets).unwrap_err();
        assert!(format!("{err:#}").contains("used twice"), "{err:#}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TEMPLATE);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn write_keeps_file_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir("perms");
        let path = dir.join("config.toml");
        std::fs::write(&path, "interval = \"5m\"\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        write(&path, &shared(), &[preset(None, "A", "5m", "17:00")]).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
