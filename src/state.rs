//! Small state that is not configuration: the last used preset.
//!
//! - Linux: `~/.local/state/incident-timer/state.toml`
//! - Windows: `%LOCALAPPDATA%\incident-timer\state.toml`
//! - macOS: `~/Library/Application Support/incident-timer/state.toml`

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Name of the last used preset.
    pub preset: Option<String>,
}

pub fn default_path() -> Option<PathBuf> {
    // No state dir on Windows and macOS.
    dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .map(|d| d.join("incident-timer").join("state.toml"))
}

/// A missing or unreadable file is an empty state: it only picks the
/// preselected preset.
pub fn load(path: &Path) -> State {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(path: &Path, state: &State) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    let text = toml::to_string(state).context("cannot serialize state")?;
    std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_tolerates_junk() {
        let dir =
            std::env::temp_dir().join(format!("incident-timer-test-{}-state", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("sub").join("state.toml");
        assert_eq!(load(&path), State::default());
        let s = State {
            preset: Some("Late \"shift\"".into()),
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        std::fs::write(&path, "preset = [").unwrap();
        assert_eq!(load(&path), State::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
