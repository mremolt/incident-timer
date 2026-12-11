# Roadmap

Status: terminal mode works on Linux/Windows/macOS (Windows/macOS untested on real
machines); tray mode is implemented and tested on Linux/GNOME only.

## Code quality pass
- [x] Vendored Rust skills in `.claude/skills` (BeautifulRust, Apollo; MIT).
- [x] Lint config (`[lints]` in Cargo.toml, `clippy.toml`, `rustfmt.toml`),
      `deny.toml`, `scripts/check.sh` (also run by `build.sh`), CI lint job.
- [x] Fixed all clippy findings; replaced unmaintained chrono with jiff
      (RUSTSEC-2026-0543).
- [x] Full code review with the `rust-review` skill; fixed: 24h interval cap
      (overflow panic), settings window repairs a broken config, Windows cfg
      linted in check.sh/CI, clearer multi-line save error, Option<PathBuf>,
      config permissions kept, settings process reaped.
- [ ] macOS-only code paths are not linted locally (no macOS std); add a
      clippy step to the macOS CI job once the repo is pushed.

## Windows (tray mode)
- [ ] Tray mode must not open a console window when started via autostart or from
      Explorer (GUI subsystem for `tray`/`settings`, e.g. separate binary or
      `FreeConsole()` on start) while terminal mode keeps its console output.
- [ ] Countdown: the tray can't show text → tooltip with remaining time; optionally
      render the minutes into the icon.
- [ ] Start at login: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` entry.
- [ ] Verify on a real Windows 11 machine: toasts (PowerShell app ID), persistent
      "Reminder" scenario, sound, settings window, single-instance lock.

## macOS
- [ ] Build via GitHub Actions (push repo first) or on a Mac; test on current macOS.
- [ ] Countdown as menu bar title (tray-icon `set_title` supports this).
- [ ] Start at login: LaunchAgent plist in `~/Library/LaunchAgents`.
- [ ] Notifications: NSUserNotificationCenter is deprecated; evaluate
      UNUserNotificationCenter (needs an .app bundle + signing). Document the
      "Alerts" style needed for persistent reminders.
- [ ] Gatekeeper: unsigned binary → document `xattr` workaround or sign/notarize.

## Distribution
- [ ] Choose a license for the project (none yet; `MIT OR Apache-2.0` is the
      Rust norm). Binaries embed egui's fonts (OFL-1.1, Ubuntu Font Licence):
      ship their notices with releases.
- [ ] Push to a Git remote so the CI workflow runs; publish binaries as release
      artifacts on version tags.
- [ ] Optional: code signing (Windows, macOS), app bundle / installer.

## Smaller items
- [ ] Tray mode logs warnings only to stderr, invisible when autostarted → log file
      (e.g. in the state/cache dir) or a notification on config errors.
- [ ] "Start at login" toggle in the settings window too.
- [ ] libayatana-appindicator prints a deprecation warning on start (harmless;
      revisit when tray-icon supports the newer glib variant or ksni).
- [ ] Desktop entry Exec quoting: backslashes in paths need double escaping (edge case).
