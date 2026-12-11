# Roadmap

Status: terminal mode works on Linux/Windows/macOS (Windows/macOS untested on real
machines); tray mode is implemented and tested on Linux/GNOME only.

## Next: code quality pass
- Install clippy + rustfmt (Fedora: `dnf install clippy rustfmt`), add lint config
  (`[lints]` in Cargo.toml, `rustfmt.toml`), consider cargo-deny / cargo-audit.
- Run the tools, fix findings, then a full code review with Rust best-practice skills.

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
