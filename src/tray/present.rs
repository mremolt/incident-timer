//! Per-platform presentation of the tray state. Compiled and tested on every
//! OS; only `Platform::CURRENT` depends on the target.
//!
//! - Linux (`AppIndicator`) and macOS (menu bar) show text next to the icon,
//!   so the countdown goes there and the icon is a monochrome glyph.
//! - The Windows tray can't show text: the minutes left are drawn into a
//!   coloured badge icon (visible on light and dark taskbars) and the
//!   tooltip carries the details.

use jiff::SignedDuration;

use super::core::ViewModel;
use crate::timer::format_countdown;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
    MacOs,
}

impl Platform {
    pub const CURRENT: Platform = if cfg!(windows) {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Linux
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconKind {
    /// Monochrome alarm clock, dimmed when stopped (GNOME top bar; macOS
    /// uses it as a template image that follows the menu bar's colours).
    Glyph { active: bool },
    /// Coloured badge: the clock when there's no text, else the text
    /// (minutes left, e.g. `12`, or hours, e.g. `3h`).
    Badge { running: bool, text: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presentation {
    /// Text next to the icon; `None` hides it.
    pub title: Option<String>,
    pub tooltip: String,
    pub icon: IconKind,
    /// Status line at the top of the menu.
    pub status: String,
    /// "Start", "Start (Early)" with a choice of presets, or "Stop".
    pub start_stop: String,
    pub checked_enabled: bool,
    /// Preset check items; empty hides them (fewer than two presets).
    pub presets: Vec<String>,
    /// Index of the checked one in `presets`.
    pub selected_preset: Option<usize>,
}

/// Windows stores the tooltip in a 128-unit UTF-16 buffer including the
/// terminating NUL (and tray-icon doesn't add one when it's full).
pub const WINDOWS_TOOLTIP_MAX: usize = 127;

pub fn present(vm: &ViewModel, platform: Platform) -> Presentation {
    let running = vm.remaining.is_some();
    let (title, tooltip, icon) = match platform {
        Platform::Linux | Platform::MacOs => (
            vm.remaining.map(format_countdown),
            format!("Incident Timer – {}", vm.status),
            IconKind::Glyph { active: running },
        ),
        Platform::Windows => {
            let tooltip = match vm.remaining {
                Some(d) => format!(
                    "Incident Timer – {} min left · {}",
                    minutes_left(d),
                    vm.status
                ),
                None => format!("Incident Timer – {}", vm.status),
            };
            (
                None,
                truncate_utf16(&tooltip, WINDOWS_TOOLTIP_MAX),
                IconKind::Badge {
                    running,
                    text: vm.remaining.and_then(badge_text),
                },
            )
        }
    };
    Presentation {
        title,
        tooltip,
        icon,
        status: vm.status.clone(),
        start_stop: match vm.selected.and_then(|i| vm.presets.get(i)) {
            _ if running => "Stop".to_owned(),
            Some(name) => format!("Start ({name})"),
            None => "Start".to_owned(),
        },
        checked_enabled: running,
        presets: vm.presets.clone(),
        selected_preset: vm.selected,
    }
}

/// Whole minutes left, rounded up: "1" during the last minute, never "0"
/// while something is still pending.
fn minutes_left(d: SignedDuration) -> i64 {
    let secs = d.as_secs().max(0);
    (secs + 59) / 60
}

/// Up to two characters for the badge: minutes below 100, else whole hours
/// (`1h`…`9h`). Longer waits show the plain clock (the tooltip has details).
fn badge_text(d: SignedDuration) -> Option<String> {
    let m = minutes_left(d);
    match m {
        0..100 => Some(m.to_string()),
        _ if m / 60 < 10 => Some(format!("{}h", m / 60)),
        _ => None,
    }
}

/// Cuts `s` to at most `max` UTF-16 units, ending with "…" if it was cut.
fn truncate_utf16(s: &str, max: usize) -> String {
    if s.encode_utf16().count() <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut units = 0;
    for c in s.chars() {
        // Leave room for the ellipsis (1 unit).
        if units + c.len_utf16() > max.saturating_sub(1) {
            break;
        }
        units += c.len_utf16();
        out.push(c);
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm(remaining_secs: Option<i64>) -> ViewModel {
        ViewModel {
            remaining: remaining_secs.map(SignedDuration::from_secs),
            status: "Next check at 09:30 · ends 17:00".into(),
            presets: Vec::new(),
            selected: None,
        }
    }

    #[test]
    fn start_names_the_selected_preset() {
        let mut v = vm(None);
        v.presets = vec!["Early".into(), "Late".into()];
        v.selected = Some(1);
        let p = present(&v, Platform::Linux);
        assert_eq!(p.start_stop, "Start (Late)");
        assert_eq!((p.presets.len(), p.selected_preset), (2, Some(1)));
        v.remaining = Some(SignedDuration::from_mins(5));
        assert_eq!(present(&v, Platform::Linux).start_stop, "Stop");
    }

    #[test]
    fn linux_and_macos_show_the_countdown_as_text() {
        for platform in [Platform::Linux, Platform::MacOs] {
            let p = present(&vm(Some(754)), platform);
            assert_eq!(p.title.as_deref(), Some("12:34"));
            assert_eq!(
                p.tooltip,
                "Incident Timer – Next check at 09:30 · ends 17:00"
            );
            assert_eq!(p.icon, IconKind::Glyph { active: true });
            assert_eq!((p.start_stop.as_str(), p.checked_enabled), ("Stop", true));

            let p = present(&vm(None), platform);
            assert_eq!(p.title, None);
            assert_eq!(p.icon, IconKind::Glyph { active: false });
            assert_eq!((p.start_stop.as_str(), p.checked_enabled), ("Start", false));
        }
    }

    #[test]
    fn windows_shows_minutes_in_icon_and_tooltip() {
        let p = present(&vm(Some(754)), Platform::Windows);
        assert_eq!(p.title, None);
        assert_eq!(
            p.tooltip,
            "Incident Timer – 13 min left · Next check at 09:30 · ends 17:00"
        );
        assert_eq!(
            p.icon,
            IconKind::Badge {
                running: true,
                text: Some("13".into())
            }
        );
        let p = present(&vm(None), Platform::Windows);
        assert_eq!(
            p.icon,
            IconKind::Badge {
                running: false,
                text: None
            }
        );
        assert_eq!(p.status, "Next check at 09:30 · ends 17:00");
    }

    #[test]
    fn badge_text_rounds_up_and_switches_to_hours() {
        let text = |secs| badge_text(SignedDuration::from_secs(secs));
        assert_eq!(text(0).as_deref(), Some("0"));
        assert_eq!(text(1).as_deref(), Some("1"));
        assert_eq!(text(60).as_deref(), Some("1"));
        assert_eq!(text(61).as_deref(), Some("2"));
        assert_eq!(text(99 * 60).as_deref(), Some("99"));
        assert_eq!(text(99 * 60 + 1).as_deref(), Some("1h"));
        assert_eq!(text(9 * 3600 + 59 * 60).as_deref(), Some("9h"));
        assert_eq!(text(10 * 3600), None);
    }

    #[test]
    fn windows_tooltip_fits_the_buffer() {
        let long = ViewModel {
            remaining: Some(SignedDuration::from_mins(5)),
            status: "ä".repeat(200),
            presets: Vec::new(),
            selected: None,
        };
        let tip = present(&long, Platform::Windows).tooltip;
        assert_eq!(tip.encode_utf16().count(), WINDOWS_TOOLTIP_MAX);
        assert!(tip.ends_with('…'));
    }

    #[test]
    fn truncation_never_splits_a_surrogate_pair() {
        let s = "😀".repeat(10); // 2 UTF-16 units each
        let t = truncate_utf16(&s, 6);
        assert_eq!(t, "😀😀…");
        assert_eq!(truncate_utf16("short", 6), "short");
    }
}
