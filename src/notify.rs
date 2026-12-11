//! Native desktop notifications via notify-rust:
//! D-Bus (org.freedesktop.Notifications) on Linux, `WinRT` toasts on Windows,
//! `UNUserNotificationCenter` on macOS (needs the `.app` bundle and the
//! user's permission, see `request_permission`).

use anyhow::{Context, Result};
use notify_rust::Notification;

use crate::config::Notice;

#[cfg(all(unix, not(target_os = "macos")))]
const SOUND: &str = "message-new-instant"; // freedesktop sound theme name
#[cfg(target_os = "windows")]
const SOUND: &str = "Reminder";
#[cfg(target_os = "macos")]
const SOUND: &str = ""; // UNUserNotificationCenter: the default sound

/// macOS: asks for permission to show notifications (the system prompt
/// appears once; later calls return the stored answer). Blocks, so call it
/// off the UI thread. Elsewhere nothing to do.
pub fn request_permission() {
    #[cfg(target_os = "macos")]
    match notify_rust::request_auth_blocking() {
        Ok(true) => {}
        Ok(false) => crate::logfile::warn(
            "notifications are not allowed: enable them for Incident Timer in \
             System Settings → Notifications",
        ),
        Err(e) => {
            crate::logfile::warn(format_args!("cannot request notification permission: {e}"));
        }
    }
}

pub fn send(notice: &Notice) -> Result<()> {
    let mut n = Notification::new();
    n.appname("Incident Timer")
        .summary(&notice.title)
        .body(&notice.message);

    #[cfg(all(unix, not(target_os = "macos")))]
    n.icon("dialog-information");

    // macOS has no per-notification urgency; persistence there is the
    // user's "Alerts" style setting in System Settings > Notifications.
    #[cfg(not(target_os = "macos"))]
    if notice.persistent {
        n.urgency(notify_rust::Urgency::Critical)
            .timeout(notify_rust::Timeout::Never);
    }
    #[cfg(target_os = "macos")]
    let _ = notice.persistent;

    if notice.sound {
        n.sound_name(SOUND);
    } else {
        #[cfg(all(unix, not(target_os = "macos")))]
        n.hint(notify_rust::Hint::SuppressSound(true));
    }

    n.show()
        .map(drop)
        .context("failed to show desktop notification")
}

/// Where the tray sends its reminders; faked in tests.
pub trait Notifier {
    fn notify(&mut self, notice: Notice);
}

/// Native notifications, sent on a background thread so the UI never blocks.
pub struct SystemNotifier;

impl Notifier for SystemNotifier {
    fn notify(&mut self, notice: Notice) {
        std::thread::spawn(move || {
            if let Err(e) = send(&notice) {
                crate::logfile::warn(format_args!("{e:#}"));
            }
        });
    }
}
