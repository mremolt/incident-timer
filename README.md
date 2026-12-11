# incident-timer

Periodic native desktop notification reminding you to check for new incidents
(e.g. in a tool running inside a Citrix session that can't notify you itself).
Stops automatically at the end of your shift.

```
incident-timer -i 15m -e 17:00
incident-timer -i 10m -e 06:00 --no-sound     # night shift, ends tomorrow 06:00
incident-timer --test                         # send one test notification
incident-timer --help
```

`--interval` and `--end` are required, as flags or in the config file.
Flags override the config file. On first run a commented template
(`config.example.toml`) is created at the default location and its path is
printed; `--help` also shows the path for your OS.

Reminders stay on screen until dismissed by default (`--no-persistent` /
`persistent = false` to let them auto-hide):

| OS | Notification API | Persistent reminders |
|---|---|---|
| Linux (GNOME) | D-Bus `org.freedesktop.Notifications` | critical urgency (also shown during Do Not Disturb) |
| Windows 11 | WinRT toast (shown as from PowerShell) | "Reminder" toast scenario |
| macOS | `NSUserNotificationCenter` | set the alert style to **Alerts** in System Settings → Notifications |

Reminders are anchored to the start time (no drift); after suspend/resume
missed reminders are collapsed into one. At the end time a final reminder
("… (last reminder)") is always posted, then the tool exits.

## Top bar mode (Linux/GNOME; Windows/macOS later)

```
incident-timer tray
```

Shows an icon with a live countdown in the GNOME top bar (requires the
"AppIndicator and KStatusNotifierItem Support" extension) and a menu:

- **Start / Stop** – the timer waits for a manual Start after launch.
- **I checked – restart countdown** – restarts the interval from now.
- **Settings…** – small window to edit the config file (keeps comments).
- **Open config file** – opens `config.toml` in your editor.
- **Start at login** – writes/removes `~/.config/autostart/incident-timer.desktop`.

At the end time the final reminder is posted and the timer stops; the app
stays in the top bar. Config changes on disk are picked up while running.
Only one tray instance can run at a time.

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
