#!/usr/bin/env bash
# Windows end-to-end checks under Wine, no VM needed:
#   - unit tests for the Windows target, including the #[ignore]d ones that
#     touch the (Wine) registry
#   - the release .exe: GUI subsystem (no console window), --version,
#     start at login via the Run key, single-instance lock
#   - the .msi, if one is given as MSI=<path> or found in dist/release/ (WiX
#     only runs on Windows: take it from a CI run's incident-timer-windows
#     artifact): install, files, shortcut, uninstall incl. start at login
# Not covered: WinRT toasts don't work under Wine (class not registered);
# notifications are tested with the Notifier fake and by users (TESTING.md).
#
# Uses a throwaway prefix in target/wine-prefix (~2 GB, on disk because /tmp
# is RAM; gone with `cargo clean`), never ~/.wine. The tray check briefly
# shows Wine's system tray window.
set -euo pipefail
cd "$(dirname "$0")/.."

command -v wine >/dev/null || { echo "wine is not installed"; exit 1; }
command -v x86_64-w64-mingw32-gcc >/dev/null || { echo "mingw64-gcc is not installed"; exit 1; }

export WINEPREFIX="$PWD/target/wine-prefix"
export WINEDEBUG=-all
export WINEDLLOVERRIDES="mscoree,mshtml=" # no Mono/Gecko install prompts
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine
TARGET=x86_64-pc-windows-gnu
EXE=target/$TARGET/release/incident-timer.exe
RUN_KEY='HKCU\Software\Microsoft\Windows\CurrentVersion\Run'

trap 'wineserver -k 2>/dev/null || true' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

if [[ ! -d $WINEPREFIX ]]; then
  echo "==> wine: creating prefix in $WINEPREFIX"
  wineboot -i >/dev/null 2>&1
fi

echo "==> wine: unit tests (incl. ignored real-OS tests)"
cargo test --quiet --target $TARGET -- --include-ignored

echo "==> wine: build"
cargo build --release --quiet --target $TARGET

echo "==> wine: GUI subsystem (no console window)"
# Capture first: `grep -q` exiting early would SIGPIPE objdump under pipefail.
headers=$(x86_64-w64-mingw32-objdump -p "$EXE")
grep -qE '^Subsystem\s+00000002' <<<"$headers" || fail "exe is not a GUI subsystem binary"

echo "==> wine: --version"
version=$(wine "$EXE" --version | tr -d '\r')
[[ $version == "incident-timer "* ]] || fail "unexpected --version output: $version"

echo "==> wine: start at login (Run key)"
wine "$EXE" autostart enable >/dev/null
value=$(wine reg query "$RUN_KEY" /v "Incident Timer" 2>/dev/null | tr -d '\r' || true)
grep -q 'incident-timer.exe' <<<"$value" || fail "Run key value missing after 'autostart enable'"
echo "    $(grep 'Incident Timer' <<<"$value" | sed 's/^ *//')"
wine "$EXE" autostart disable >/dev/null
if wine reg query "$RUN_KEY" /v "Incident Timer" >/dev/null 2>&1; then
  fail "Run key value still present after 'autostart disable'"
fi

echo "==> wine: single instance"
lock="$WINEPREFIX/drive_c/users/$USER/AppData/Local/Temp/incident-timer-tray.lock"
rm -f "$lock"
wine "$EXE" >/dev/null 2>&1 &
tray=$!
for _ in $(seq 60); do
  [[ -f $lock ]] && break
  kill -0 $tray 2>/dev/null || fail "tray exited during startup"
  sleep 0.5
done
[[ -f $lock ]] || fail "tray did not create its lock file"
sleep 2 # let it finish starting
kill -0 $tray 2>/dev/null || fail "tray exited after startup"
set +e
second=$(wine "$EXE" 2>&1 | tr -d '\r')
status=$?
set -e
[[ $status -eq 2 && $second == *"already running"* ]] \
  || fail "second instance: exit $status, output: $second"

msi=${MSI:-}
if [[ -z $msi ]]; then
  for f in dist/release/*.msi; do [[ -f $f ]] && msi=$f; done
fi
if [[ -n $msi ]]; then
  echo "==> wine: msi install/uninstall ($msi)"
  user_dir="$WINEPREFIX/drive_c/users/$USER"
  app_dir="$user_dir/AppData/Local/Programs/Incident Timer"
  shortcut="$user_dir/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Incident Timer.lnk"
  wine msiexec /i "$(winepath -w "$msi")" /qn || fail "msi install failed"
  for f in incident-timer.exe LICENSE.txt README.md THIRD-PARTY-NOTICES.html; do
    [[ -f $app_dir/$f ]] || fail "msi did not install $f"
  done
  [[ -f $shortcut ]] || fail "msi did not create the Start menu shortcut"
  wine "$app_dir/incident-timer.exe" autostart enable >/dev/null
  # Must be on (pointing at the installed exe) for the uninstall check to mean anything.
  value=$(wine reg query "$RUN_KEY" /v "Incident Timer" 2>/dev/null | tr -d '\r' || true)
  grep -q 'AppData\\Local\\Programs\\Incident Timer\\incident-timer.exe' <<<"$value" \
    || fail "start at login doesn't point at the installed exe: $value"
  wine msiexec /x "$(winepath -w "$msi")" /qn || fail "msi uninstall failed"
  [[ ! -e $app_dir ]] || fail "uninstall left $app_dir behind"
  [[ ! -e $shortcut ]] || fail "uninstall left the Start menu shortcut behind"
  if wine reg query "$RUN_KEY" /v "Incident Timer" >/dev/null 2>&1; then
    fail "uninstall left the start-at-login Run value behind"
  fi
else
  echo "==> wine: skipping msi checks (no MSI=<path>, nothing in dist/release/)"
fi

echo "==> wine: all checks passed"
