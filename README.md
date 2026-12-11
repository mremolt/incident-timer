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

## Build

Requires Rust (stable). `cargo test`, then:

- `scripts/build.sh` – Linux binary, plus Windows `.exe` if the mingw cross
  toolchain is installed (Fedora: `dnf install mingw64-gcc rust-std-static-x86_64-pc-windows-gnu`).
- macOS: `cargo build --release` on a Mac, or use the GitHub Actions workflow
  (`.github/workflows/build.yml`), which builds Linux, Windows and macOS
  (arm64 + x86_64) binaries as artifacts.

Binaries are unsigned: macOS Gatekeeper needs `xattr -d com.apple.quarantine <file>`
(or System Settings → Privacy & Security → Open Anyway), Windows SmartScreen may
warn on first start.
