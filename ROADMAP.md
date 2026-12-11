# Roadmap

Status: a tray-only app (terminal mode was removed). Linux/GNOME is tested for
real; Windows is covered by unit tests + Wine (`scripts/wine-e2e.sh`); macOS only
by unit tests so far, plus CI once the repo is pushed. See TESTING.md.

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
- [x] macOS-only code paths: clippy step in the macOS CI job (not linted
      locally, no macOS std) – takes effect once the repo is pushed.
- [x] Tray split into a pure core, per-platform presentation and a controller
      with service traits (notifier, start at login, desktop, view), tested
      with fakes on every OS.

## Windows (tray mode)
- [x] No console window: the exe uses the GUI subsystem (terminal mode removed);
      fatal errors are shown as a notification.
- [x] Countdown: badge icon with the minutes left, details in the tooltip
      (capped to the 127-character buffer).
- [x] Start at login: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
      value `Incident Timer` (tested under Wine and in CI).
- [ ] Verify on a real Windows 11 machine (TESTING.md checklist): toasts
      (PowerShell app ID), persistent "Reminder" scenario, sound, badge
      readability on light/dark taskbars, settings window, single instance.
- [ ] Start at login switched off in Settings → Apps → Startup
      (`StartupApproved\Run`) still shows as on in the menu.

## macOS
- [ ] Build via GitHub Actions (push repo first) or on a Mac; test on current
      macOS with the TESTING.md checklist.
- [x] Countdown as menu bar title; icon as template image; no Dock icon
      (accessory activation policy).
- [x] Start at login: LaunchAgent `~/Library/LaunchAgents/incident-timer.tray.plist`.
- [ ] Notifications: today notify-rust's deprecated `NSUserNotificationCenter`
      backend, which borrows Finder's bundle id (to verify). Next step: an
      `.app` bundle (Info.plist with `LSUIElement`, ad-hoc signed in CI), then
      notify-rust's `preview-macos-un` feature (`UNUserNotificationCenter`,
      needs the bundle). Can't be tested locally – needs a Mac user.
- [x] Gatekeeper: `xattr` workaround documented (README, TESTING.md);
      signing/notarization stays under Distribution.

## Distribution
- [ ] Choose a license for the project (none yet; `MIT OR Apache-2.0` is the
      Rust norm). Binaries embed egui's fonts (OFL-1.1, Ubuntu Font Licence):
      ship their notices with releases.
- [ ] Push to a Git remote so the CI workflow runs; publish binaries as release
      artifacts on version tags.
- [ ] Optional: code signing (Windows, macOS), app bundle / installer.

## Smaller items
- [ ] Tray mode logs warnings only to stderr, invisible when autostarted (and
      always on Windows) → log file (e.g. in the state/cache dir) or a
      notification on config errors.
- [ ] "Start at login" toggle in the settings window too.
- [ ] libayatana-appindicator prints a deprecation warning on start (harmless;
      revisit when tray-icon supports the newer glib variant or ksni).
- [x] Desktop entry Exec quoting: backslashes in paths are escaped twice.
