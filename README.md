# incident-timer

Periodic native desktop notification reminding you to check for new incidents
(e.g. in a tool running inside a Citrix session that can't notify you itself).
Stops automatically at the end of your shift.

A small app for the top bar / system tray with a live countdown:

```
incident-timer                  # run in the tray (the default)
incident-timer settings         # open the settings window
incident-timer test             # send one test notification
incident-timer --help
```

Settings live in a config file. On first start a commented template
(`config.example.toml`) is created at the default location (`--help` shows the
path for your OS); edit it via **Settings…** in the menu or in a text editor.
Changes on disk are picked up while running. `interval` and `end` are required.

The menu:

- **Start / Stop** – the timer waits for a manual Start after launch.
- **I checked – restart countdown** – restarts the interval from now.
- **Settings…** – small window to edit the config file (keeps comments).
- **Open config file** – opens `config.toml` in your editor.
- **Start at login** – writes/removes `~/.config/autostart/incident-timer.desktop`.
- **Quit**

Reminders are anchored to the start time (no drift); after suspend/resume
missed reminders are collapsed into one. At the end time a final reminder
("… (last reminder)") is posted and the timer stops; the app stays in the tray.
Only one instance can run at a time.

Reminders stay on screen until dismissed by default (`persistent = false` to
let them auto-hide):

| OS | Notification API | Persistent reminders |
|---|---|---|
| Linux (GNOME) | D-Bus `org.freedesktop.Notifications` | critical urgency (also shown during Do Not Disturb) |
| Windows 11 | WinRT toast (shown as from PowerShell) | "Reminder" toast scenario |
| macOS | `NSUserNotificationCenter` | set the alert style to **Alerts** in System Settings → Notifications |

On GNOME the tray needs the "AppIndicator and KStatusNotifierItem Support"
extension.

## Build

Requires Rust (stable); on Linux also GTK 3 headers
(Fedora: `dnf install gtk3-devel`, Debian/Ubuntu: `apt install libgtk-3-dev`).
`cargo test`, then:

- `scripts/build.sh` – Linux binary, plus Windows `.exe` if the mingw cross
  toolchain is installed (Fedora: `dnf install mingw64-gcc rust-std-static-x86_64-pc-windows-gnu`).
- macOS: `cargo build --release` on a Mac, or use the GitHub Actions workflow
  (`.github/workflows/build.yml`), which builds Linux, Windows and macOS
  (arm64 + x86_64) binaries as artifacts.

Binaries are unsigned: macOS Gatekeeper needs `xattr -d com.apple.quarantine <file>`
(or System Settings → Privacy & Security → Open Anyway), Windows SmartScreen may
warn on first start.
