//! Log file for the tray, whose stderr nobody sees when it starts at login
//! (and never on Windows). Messages also go to stderr for terminal runs.
//!
//! - Linux: `~/.local/state/incident-timer/incident-timer.log`
//! - Windows: `%LOCALAPPDATA%\incident-timer\incident-timer.log`
//! - macOS: `~/Library/Logs/incident-timer.log`
//!
//! Over 1 MB the file is moved to `….log.1` (one old file is kept).

use std::fmt::Display;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result};
use jiff::ZonedDateTime;

const MAX_SIZE: u64 = 1_000_000;

static FILE: Mutex<Option<File>> = Mutex::new(None);

pub fn default_path() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        dirs::home_dir().map(|h| h.join("Library/Logs/incident-timer.log"))
    } else {
        // No state dir on Windows: %LOCALAPPDATA% instead.
        dirs::state_dir()
            .or_else(dirs::data_local_dir)
            .map(|d| d.join("incident-timer").join("incident-timer.log"))
    }
}

/// Starts appending to `path` (rotating it first if it's too big).
pub fn init(path: &Path) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    rotate(path, MAX_SIZE)?;
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("cannot open log file {}", path.display()))?;
    *FILE.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
    Ok(())
}

pub fn info(msg: impl Display) {
    write("info", &msg);
}

pub fn warn(msg: impl Display) {
    write("warning", &msg);
}

pub fn error(msg: impl Display) {
    write("error", &msg);
}

fn write(level: &str, msg: &dyn Display) {
    eprintln!("{level}: {msg}");
    let mut file = FILE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(f) = file.as_mut() {
        // Nowhere left to report a failing log write.
        let _ = writeln!(f, "{}", line(&ZonedDateTime::now(), level, msg));
    }
}

fn line(now: &ZonedDateTime, level: &str, msg: &dyn Display) -> String {
    format!("{} {level}: {msg}", now.strftime("%Y-%m-%d %H:%M:%S"))
}

/// Moves `path` to `path.1` once it's larger than `max` bytes.
fn rotate(path: &Path, max: u64) -> Result<()> {
    let too_big = std::fs::metadata(path).is_ok_and(|m| m.len() > max);
    if too_big {
        let old = path.with_extension("log.1");
        std::fs::rename(path, &old)
            .with_context(|| format!("cannot rotate log file {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_have_time_and_level() {
        let now: ZonedDateTime = "2026-12-11T09:05:03[UTC]".parse().unwrap();
        assert_eq!(
            line(&now, "warning", &"config broken"),
            "2026-12-11 09:05:03 warning: config broken"
        );
    }

    #[test]
    fn rotates_only_big_files() {
        let dir =
            std::env::temp_dir().join(format!("incident-timer-test-{}-log", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("incident-timer.log");
        std::fs::write(&path, "small").unwrap();
        rotate(&path, 10).unwrap();
        assert!(path.exists());
        std::fs::write(&path, "more than ten bytes").unwrap();
        rotate(&path, 10).unwrap();
        assert!(!path.exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("incident-timer.log.1")).unwrap(),
            "more than ten bytes"
        );
        rotate(&path, 10).unwrap(); // missing file is fine
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn default_path_is_per_user() {
        let p = default_path().unwrap();
        assert!(p.ends_with("incident-timer.log"), "{}", p.display());
    }
}
