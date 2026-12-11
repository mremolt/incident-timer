# Testing

## Automated

| What | Where it runs |
|---|---|
| `cargo test`: timer, config, tray logic with fake services, per-OS presentation, icon pixels, start-at-login entry text and files, single-instance lock | every OS |
| `cargo test -- --include-ignored`: also tests that touch real OS state (a test value in the Windows `Run` key, removed again) | CI, Wine, on request |
| macOS-only tests (`plutil -lint` on the LaunchAgent plist) | macOS (CI or a Mac) |
| `scripts/check.sh`: fmt, clippy (Linux + Windows cfg), tests, Wine end-to-end, cargo deny | Linux dev machine |
| `scripts/wine-e2e.sh`: Windows tests under Wine, GUI subsystem, `--version`, `Run` key via `autostart enable/disable`, single instance | Linux with Wine + mingw |
| CI (`.github/workflows/build.yml`): lint, clippy on macOS, tests on Linux/Windows/macOS | GitHub Actions |

Not covered automatically: notifications on Windows (WinRT toasts don't run
under Wine) and macOS, how the tray actually looks, and login behaviour. That's
what the manual checklist is for.

## Manual checklist (please report results)

If you're on Windows or macOS, please also run this in a checkout and send the
output:

```
cargo test -- --include-ignored
```

(The ignored tests write a test value to the Windows `Run` key and remove it
again; nothing else of yours is touched.)

Then go through the list for your OS and note anything that doesn't match.

### All OSes
1. Start the app (double-click or `incident-timer`). No console window, an
   alarm-clock icon appears in the tray / top bar / menu bar.
2. Start it a second time: it refuses ("already running"; on Windows as a
   notification), the first one keeps running.
3. Menu → **Settings…**: the window opens with one preset "Default" (15m,
   18:00); set its interval to `1m` and the end time a few minutes from now,
   Save.
4. Menu → **Start**: the countdown starts (see per-OS notes for where it shows).
5. After a minute: a notification appears, **with sound**, and **stays** until
   dismissed (unless `persistent = false`).
6. Menu → **I checked**: the countdown restarts from the full interval.
7. At the end time: "… (last reminder)" notification, timer stops, status
   "Stopped – end time reached".
8. Menu → **Open config file**: opens `config.toml` in an editor; change the
   interval while running, save: the countdown adjusts within a second.
9. Menu → **Settings…** → tick **Start at login**, Save; log out and in (or
   reboot): the app starts. Then untick it, Save, and check it doesn't start
   next time.
10. Presets: in **Settings…** click **+ Add preset**, name it e.g. `Late &
    night` (interval `2m`), Save. The menu shows both presets as check items
    and "Start (Default)". Check the other one: "Start (Late & night)"; Start,
    then switch back while running: the countdown restarts with `1m`.
11. Settings: "Customize" on a preset, set its own title, Save: its reminders use that
    title, the other preset's don't. Reorder with Up/Down: the menu order follows.
    Rename the checked preset, Save: it stays checked.
12. Quit and start again: the last used preset is still checked.
13. Menu → **Quit**: the icon disappears.

### Windows 11
- Countdown: the icon shows the minutes left as a number (blue badge;
  grey with a clock when stopped). Hover: tooltip "… 13 min left · Next check
  at …". Readable on a light **and** a dark taskbar?
- Icons may land in the taskbar overflow (^). Drag it next to the clock.
- `incident-timer --help | more` in cmd shows the help (the exe has no
  console of its own).
- SmartScreen may warn on first start (unsigned): "More info" → "Run anyway".
- Notifications appear as from "Windows PowerShell"; persistent ones use the
  "Reminder" style (stay until dismissed).
- Start at login: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` has
  an `Incident Timer` value. Switching it off under Settings → Apps →
  Startup shows as unticked in the app's settings window too.

### macOS
- Install from the `.dmg` (drag to Applications). Gatekeeper: run
  `xattr -dr com.apple.quarantine "/Applications/Incident Timer.app"` (or
  System Settings → Privacy & Security → Open Anyway).
- The icon follows the menu bar colour (light/dark); the countdown shows
  next to it as text. **No Dock icon** while the tray runs.
- First start: macOS asks whether Incident Timer may send notifications →
  Allow. Notifications appear as from **Incident Timer**, with the default
  sound. For reminders that stay on screen, set its style to **Alerts** in
  System Settings → Notifications → Incident Timer.
- Start at login: `~/Library/LaunchAgents/incident-timer.tray.plist`. macOS
  may show a "Background item added" notice.

### Linux (GNOME)
- Needs the "AppIndicator and KStatusNotifierItem Support" extension.
- The countdown shows as text next to the icon.
- Start at login: `~/.config/autostart/incident-timer.desktop`.
- Headless checks of a running instance: `scripts/tray-dbus.sh <pid>
  layout|label|click <id>`.
