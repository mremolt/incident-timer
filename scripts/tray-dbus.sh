#!/usr/bin/env bash
# Drives a running tray instance over D-Bus (Linux/GNOME), for headless testing.
# usage: scripts/tray-dbus.sh <pid> layout|checks|label|click <menu-id>
# Menu ids shift when items are added (e.g. preset check items): run `layout` first.
# Find the pid with `ps -C incident-timer -o pid,args` (pgrep -f matches your own shell).
P=/org/ayatana/NotificationItem/tray_icon_tray_app_incident_timer
pid=$1; shift
for n in $(gdbus call --session -d org.freedesktop.DBus -o /org/freedesktop/DBus -m org.freedesktop.DBus.ListNames | grep -oE ':1\.[0-9]+'); do
  p=$(gdbus call --session -d org.freedesktop.DBus -o /org/freedesktop/DBus -m org.freedesktop.DBus.GetConnectionUnixProcessID "$n" 2>/dev/null | grep -oE '[0-9]+' | tail -1)
  if [ "$p" = "$pid" ] && timeout 1 gdbus call --session -d "$n" -o $P -m org.freedesktop.DBus.Properties.Get org.kde.StatusNotifierItem XAyatanaLabel >/dev/null 2>&1; then B=$n; break; fi
done
[ -z "$B" ] && { echo "no tray bus for pid $pid"; exit 1; }
case $1 in
  layout) gdbus call --session -d $B -o $P/Menu -m com.canonical.dbusmenu.GetLayout -- 0 -1 '["label"]' | grep -oE "\(([0-9]+), \{'label': <'[^']*'>" | sed 1d ;;
  checks) gdbus call --session -d $B -o $P/Menu -m com.canonical.dbusmenu.GetLayout -- 0 -1 '["label","toggle-state"]' | grep -oE "\(([0-9]+), \{[^}]*'toggle-state': <[0-9]+>" | sed -E "s/\{'label': <'([^']*)'>, 'toggle-state': <([0-9]+)>/\1 checked=\2/" ;;
  label)  gdbus call --session -d $B -o $P -m org.freedesktop.DBus.Properties.Get org.kde.StatusNotifierItem XAyatanaLabel ;;
  click)  gdbus call --session -d $B -o $P/Menu -m com.canonical.dbusmenu.Event -- "$2" clicked '<"">' 0 >/dev/null ;;
esac
