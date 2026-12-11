//! Native desktop notifications via notify-rust:
//! D-Bus (org.freedesktop.Notifications) on Linux, `WinRT` toasts on Windows,
//! `NSUserNotificationCenter` on macOS.

use anyhow::{Context, Result};
use notify_rust::Notification;

use crate::config::Notice;

#[cfg(all(unix, not(target_os = "macos")))]
const SOUND: &str = "message-new-instant"; // freedesktop sound theme name
#[cfg(target_os = "windows")]
const SOUND: &str = "Reminder";
#[cfg(target_os = "macos")]
const SOUND: &str = "NSUserNotificationDefaultSoundName";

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
