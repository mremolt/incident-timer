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
path for your OS) with one preset, "Default": a reminder every 15 minutes
until 18:00, so **Start** works right away. Edit it via **Settings…** in the
menu or in a text editor. Changes on disk are picked up while running.

**Presets** are named timers (`[[preset]]` tables with `name`, `interval`,
`end`), e.g. one per shift. The notification keys (`title`, `message`,
`sound`, `persistent`) at the top are shared; a preset may override any of
them. In the settings window presets are a table: add, rename, reorder (the
order is the menu order), delete, and "Customize" for a preset's own notification
settings. A config file from 0.3 or older (top-level `interval`/`end`) is
read as one preset named "Default" and converted on the next Save.

The menu:

- **Start / Stop** – the timer waits for a manual Start after launch. With
  two or more presets it says which one it starts, e.g. "Start (Early)".
- **I checked – restart countdown** – restarts the interval from now.
- **Presets** (with two or more) – check items; the checked one is what Start
  runs. Picking another while running switches right away and restarts the
  countdown. The last used one is preselected next time (kept in
  `state.toml` next to the log file; macOS: `~/Library/Application
  Support/incident-timer/`).
- **Settings…** – small window to edit the config file (keeps comments).
- **Open config file** – opens `config.toml` in your editor.
- **Open log file** – warnings and errors, e.g. why the config can't be used
  (Linux `~/.local/state/incident-timer/incident-timer.log`, Windows
  `%LOCALAPPDATA%\incident-timer\incident-timer.log`, macOS
  `~/Library/Logs/incident-timer.log`). A broken config also shows a
  notification.
- **Quit**

**Start at login** is a checkbox in the settings window (applied on Save), or
`incident-timer autostart enable|disable|status`. Linux:
`~/.config/autostart/incident-timer.desktop`; Windows: `Incident Timer` value
under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; macOS:
`~/Library/LaunchAgents/incident-timer.tray.plist`.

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
| macOS | `UNUserNotificationCenter` (asks for permission on first start) | set the alert style to **Alerts** in System Settings → Notifications → Incident Timer |

Where the countdown shows:

- **Linux (GNOME):** as text next to the icon. Needs the "AppIndicator and
  KStatusNotifierItem Support" extension.
- **macOS:** as text next to the icon in the menu bar; no Dock icon.
  Notifications appear as from "Incident Timer"; macOS asks for permission
  on the first start. They need the `.app` from the `.dmg` (a bare binary
  can't send notifications).
- **Windows:** the tray can't show text, so the icon is a badge with the
  minutes left (hours as `3h`), details in the tooltip. The exe has no
  console window; errors at startup (e.g. "already running") appear as a
  notification. `--help` and other text output only show when redirected,
  e.g. `incident-timer --help | more`.

See [TESTING.md](TESTING.md) for what is tested where and a manual checklist.

## Install

Download a package from the GitHub releases page:

- **Linux:** `.deb` (Debian/Ubuntu) or `.rpm` (Fedora, openSUSE, …); both
  pull in GTK 3 and libayatana-appindicator. Or the `.tar.gz` with the plain
  binary (needs those libraries installed). Any distro with glibc 2.35
  (Ubuntu 22.04) or newer.
- **Windows:** `.msi` – installs for the current user (no admin rights) to
  `%LOCALAPPDATA%\Programs\Incident Timer` with a Start menu entry; uninstalling
  also removes "Start at login". Or the `.zip` with `incident-timer.exe`: put it
  anywhere and start it.
  SmartScreen may warn on first start (unsigned): "More info" → "Run anyway".
- **macOS (Apple Silicon):** `.dmg` with `Incident Timer.app`;
  drag it to Applications. It's only ad-hoc signed, so Gatekeeper blocks the
  first start: run `xattr -dr com.apple.quarantine "/Applications/Incident Timer.app"`
  (or System Settings → Privacy & Security → Open Anyway).

Each package includes `THIRD-PARTY-NOTICES.html` with the licenses of the
bundled crates and fonts.

## Build

Requires Rust (stable); on Linux also GTK 3 headers
(Fedora: `dnf install gtk3-devel`, Debian/Ubuntu: `apt install libgtk-3-dev`).
`cargo test`, then:

- `scripts/build.sh` – Linux binary, plus Windows `.exe` if the mingw cross
  toolchain is installed (Fedora: `dnf install mingw64-gcc rust-std-static-x86_64-pc-windows-gnu`).
- `scripts/package.sh linux|windows|macos` – release packages into
  `dist/release/` (uses `cargo-about`, `cargo-deb` and `cargo-generate-rpm` if
  installed).
- CI (`.github/workflows/build.yml`) lints, tests and packages on Linux, Windows
  and macOS for every push; pushing a tag `vX.Y.Z` that matches the Cargo.toml
  version publishes the packages as a GitHub release:
  `git tag v1.0.0 && git push origin v1.0.0`.

## License

MIT, see [LICENSE](LICENSE).
