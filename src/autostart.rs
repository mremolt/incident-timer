//! Start-at-login integration. Linux: XDG autostart `.desktop` entry.
//! Windows/macOS: not implemented yet (menu item is disabled there).

use std::path::Path;

use anyhow::Result;

pub const SUPPORTED: bool = cfg!(all(unix, not(target_os = "macos")));

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::{Path, Result};
    use anyhow::{Context, anyhow};
    use std::path::PathBuf;

    fn entry_path() -> Result<PathBuf> {
        let dir = dirs::config_dir().ok_or_else(|| anyhow!("no config directory"))?;
        Ok(dir.join("autostart").join("incident-timer.desktop"))
    }

    pub fn is_enabled() -> bool {
        entry_path().is_ok_and(|p| p.exists())
    }

    pub fn enable(config: Option<&Path>) -> Result<()> {
        let path = entry_path()?;
        let exe = std::env::current_exe().context("cannot determine executable path")?;
        let config_arg = config
            .map(|c| format!(" --config {}", quote(&c.to_string_lossy())))
            .unwrap_or_default();
        let exec = format!("{} tray{config_arg}", quote(&exe.to_string_lossy()));
        let content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Incident Timer\n\
             Comment=Reminds you to check for new incidents\n\
             Exec={exec}\n\
             Icon=alarm-symbolic\n\
             Terminal=false\n\
             X-GNOME-Autostart-enabled=true\n"
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, content).with_context(|| format!("cannot write {}", path.display()))
    }

    pub fn disable() -> Result<()> {
        let path = entry_path()?;
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("cannot remove {}", path.display()))
            }
            _ => Ok(()),
        }
    }

    /// Quotes an Exec argument per the Desktop Entry spec.
    pub(super) fn quote(arg: &str) -> String {
        if !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c))
        {
            return arg.to_owned();
        }
        let mut out = String::from("\"");
        for c in arg.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
        // `%` must be doubled in Exec values.
        out.replace('%', "%%")
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
mod imp {
    use super::{Path, Result};
    pub fn is_enabled() -> bool {
        false
    }
    pub fn enable(_config: Option<&Path>) -> Result<()> {
        anyhow::bail!("start at login is not supported on this OS yet")
    }
    #[expect(
        clippy::unnecessary_wraps,
        reason = "same signature as the Linux implementation"
    )]
    pub fn disable() -> Result<()> {
        Ok(())
    }
}

/// Start-at-login service; faked in tests.
pub trait Autostart {
    /// False if this OS has no implementation (the menu item is disabled).
    fn supported(&self) -> bool;
    fn is_enabled(&self) -> bool;
    /// Starts the tray at login, with `--config` if `config` is given.
    fn enable(&mut self, config: Option<&Path>) -> Result<()>;
    fn disable(&mut self) -> Result<()>;
}

/// The current user's real start-at-login entry.
pub struct SystemAutostart;

impl Autostart for SystemAutostart {
    fn supported(&self) -> bool {
        SUPPORTED
    }
    fn is_enabled(&self) -> bool {
        imp::is_enabled()
    }
    fn enable(&mut self, config: Option<&Path>) -> Result<()> {
        imp::enable(config)
    }
    fn disable(&mut self) -> Result<()> {
        imp::disable()
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::imp::quote;

    #[test]
    fn quotes_exec_args() {
        assert_eq!(quote("/usr/bin/incident-timer"), "/usr/bin/incident-timer");
        assert_eq!(quote("/home/a b/x"), "\"/home/a b/x\"");
        assert_eq!(quote("/a$b\"c"), "\"/a\\$b\\\"c\"");
        assert_eq!(quote("/50%"), "\"/50%%\"");
    }
}
