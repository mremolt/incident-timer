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

## Before 1.0.0 (ideas, not designed yet)
- [x] **Next step:** macOS Apple Silicon only – drop the `x86_64-apple-darwin`
      build and the `lipo` universal binary (Intel Macs are very low priority).
      Halves the compile time on the scarce macOS arm64 runners. Then the .dmg
      becomes `…-macos-arm64.dmg`; update README/TESTING ("universal").
- [x] Usable defaults: a new config works out of the box (interval 15m, end
      18:00) instead of "Not configured" on first start.
- [x] "Start at login" only in the settings window (dropped from the tray
      menu); the Linux autostart entry uses the app icon.
- [x] Several configured timers as **named presets** (decided: no weekly
      schedule – service hours are neither predictable nor on fixed weekdays).
      Picked from the tray menu when starting; the last used preset is
      preselected next time. Decided design:
      - Config: shared notification keys at the top (`title`, `message`,
        `sound`, `persistent`), then one `[[preset]]` table per preset with
        `name` (unique), `interval`, `end`; a preset may override any of the
        shared notification keys (decided 2026-12-11).
      - Tray menu: presets as check items between "I checked" and
        "Settings…" (only with two or more presets); Start uses the checked
        one ("Start (Early)"), the status line names it. Picking another one
        while running switches right away and restarts the countdown.
      - Settings window: a table of all presets (name, interval, end, "Customize" for
        the overrides, Up/Down to reorder = menu order, delete), "+ Add preset";
        renaming = editing the name, the state file follows the rename.
      - Last used preset: by name in a state file (OS state dir, e.g.
        `~/.local/state/incident-timer/state.toml`), not in the config; falls
        back to the first preset if it no longer exists.
      - New configs contain preset `Default` (15m, 18:00) – see above.
      - Migration: an old file's top-level `interval`/`end` reads as the first
        preset named `Default`; the tray works with old files unchanged, the
        settings window writes the new format on the next save; renaming is
        done in the settings window.
      - Comment-preserving edits of `[[preset]]` tables with the `toml_edit`
        crate (the shared top-level keys keep the line-based edit, which
        fills in the template's commented-out lines in place).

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
- [x] Start at login switched off in Settings → Apps → Startup
      (`StartupApproved\Run`) shows as off; our toggle switches it on again.

## macOS
- [x] Built and tested (unit tests, clippy, `plutil`) by GitHub Actions; packaged
      as an Apple Silicon `.app` in a `.dmg`.
- [ ] Test on a real Mac with the TESTING.md checklist (needs a Mac user).
- [x] Countdown as menu bar title; icon as template image; no Dock icon
      (accessory activation policy).
- [x] Start at login: LaunchAgent `~/Library/LaunchAgents/incident-timer.tray.plist`.
- [x] Notifications via `UNUserNotificationCenter` (notify-rust feature
      `preview-macos-un`) in the `.app` bundle (`io.github.mremolt.incident-timer`,
      ad-hoc signed); permission requested at start. Linted/built in CI only –
      verify on a real Mac (permission prompt, default sound, "Alerts" style).
- [x] Gatekeeper: `xattr` workaround documented (README, TESTING.md);
      signing/notarization stays under Distribution.

## Distribution
- [x] License: MIT (`LICENSE`).
- [x] Release packages built by CI on every push, published as a GitHub
      release for `v*` tags: Linux `.tar.gz`, `.deb`, `.rpm`, Windows `.zip` + `.msi`, macOS
      Apple Silicon `.app` in a `.dmg` (ad-hoc signed); each with LICENSE and
      THIRD-PARTY-NOTICES.html (cargo-about).
- [x] Pushed to `git@github.com:mremolt/incident-timer.git`; CI green on Linux,
      Windows and macOS incl. all packages. `.rpm` install verified on Fedora
      (Nobara). Superseded runs are cancelled automatically.
- [x] App icon (blue badge + clock) from the tray renderer: Windows exe
      resource (+ version info) and MSI, macOS `.icns`, Linux hicolor PNGs in
      .deb/.rpm. Committed in `packaging/icons/`, kept current by a test
      (`UPDATE_ICONS=1 cargo test icon_files`).
- [x] Windows installer: per-user `.msi` (WiX v6, built in CI; install/uninstall
      tested under Wine with an MSI from CI: `MSI=<path> scripts/wine-e2e.sh`).
- [x] First CI build of the `.msi`; Wine install test passes with it.
- [ ] Optional: trusted signing – Apple Developer ID + notarization
      ($99/year), Windows certificate (paid; SignPath Foundation is free for
      qualifying open-source projects).

## Smaller items
- [x] Log file (Linux `~/.local/state/incident-timer/`, Windows
      `%LOCALAPPDATA%\incident-timer\`, macOS `~/Library/Logs/`), "Open log
      file" menu entry, and a notification once per distinct config error.
- [x] "Start at login" checkbox in the settings window too (applied on Save).
- [ ] libayatana-appindicator prints a deprecation warning on start (harmless;
      revisit when tray-icon supports the newer glib variant or ksni).
- [x] Desktop entry Exec quoting: backslashes in paths are escaped twice.
