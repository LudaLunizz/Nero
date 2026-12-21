#!/usr/bin/env bash
# Install Nero for KDE Plasma (6.8 or newer, Wayland) for this user: the nero
# KWin script, switched on and loaded at once (an update runs after the next login:
# KWin keeps a loaded script's code until it restarts), and nero-session
# (~/.local/bin; the KWin script's first call starts it), built with cargo unless
# SESSION_BIN=path names a built one.
#   kde/install.sh            install or update
# The first install also turns on KDE's own per-monitor desktops (GNOME Nero's
# nero-workspaces), 4 of them and the switch OSD, keeping the old values for --remove.
#   kde/install.sh --remove   switch off and remove (the saved layout and desktops are kept)
set -euo pipefail
cd "$(dirname "$0")"
command -v kpackagetool6 >/dev/null || { echo "kde/install.sh: kpackagetool6 not found (package kf6-kpackage / kpackagetool6)" >&2; exit 1; }
kwin() { busctl --user call org.kde.KWin /Scripting org.kde.kwin.Scripting "$@"; }
BIN="$HOME/.local/bin"
UNITS="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
DBUS="${XDG_DATA_HOME:-$HOME/.local/share}/dbus-1/services"
kcfg() { kreadconfig6 --file kwinrc --group "$1" --key "$2" ${3:+--default "$3"}; }
setcfg() { kwriteconfig6 --file kwinrc --group "$1" --key "$2" --type bool "$3"; }
vdm() { busctl --user "$1" org.kde.KWin /VirtualDesktopManager org.kde.KWin.VirtualDesktopManager "${@:2}"; }
reload_bus() { busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig >/dev/null || true; }

if [ "${1:-}" = --remove ]; then
  kwin unloadScript s nero >/dev/null || true
  kwriteconfig6 --file kwinrc --group Plugins --key neroEnabled false
  kpackagetool6 --type KWin/Script --remove nero >/dev/null 2>&1 || true
  saved="$(kcfg Script-nero SavedWorkspaces)"
  if [ -n "$saved" ]; then
    setcfg Windows PerOutputVirtualDesktops "${saved%,*}"
    setcfg Plugins desktopchangeosdEnabled "${saved#*,}"
    kwriteconfig6 --file kwinrc --group Script-nero --key SavedWorkspaces --delete
    busctl --user call org.kde.KWin /KWin org.kde.KWin reconfigure
  fi
  systemctl --user stop nero-session.service 2>/dev/null || true
  rm -f "$BIN/nero-session" "$UNITS/nero-session.service" "$DBUS/io.github.LudaLunizz.Nero.service"
  systemctl --user daemon-reload
  reload_bus
  echo "Nero for KDE removed"
  exit 0
fi
if [ -z "${SESSION_BIN:-}" ]; then
  cargo build --release -j "${JOBS:-9}" --manifest-path session/Cargo.toml
  SESSION_BIN="$(cargo metadata --format-version 1 --no-deps --manifest-path session/Cargo.toml | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/release/nero-session"
fi
mkdir -p "$BIN" "$UNITS" "$DBUS"
# through a temp name: a running binary cannot be overwritten in place
install -m 0755 "$SESSION_BIN" "$BIN/.nero-session.new"
mv -f "$BIN/.nero-session.new" "$BIN/nero-session"
install -m 0644 session/nero-session.service "$UNITS/nero-session.service"
install -m 0644 session/io.github.LudaLunizz.Nero.service "$DBUS/io.github.LudaLunizz.Nero.service"
systemctl --user daemon-reload
systemctl --user try-restart nero-session.service
reload_bus

upgrade=
if kpackagetool6 --type KWin/Script --show nero >/dev/null 2>&1; then upgrade=1; fi
# The script is installed after this block, so a run that failed in it is completed
# by the next one; SavedWorkspaces keeps the values from before the first try.
if [ -z "$(kcfg Script-nero SavedWorkspaces)" ] || [ -z "$upgrade" ]; then
  [ -n "$(kcfg Script-nero SavedWorkspaces)" ] || kwriteconfig6 --file kwinrc --group Script-nero --key SavedWorkspaces \
    "$(kcfg Windows PerOutputVirtualDesktops false),$(kcfg Plugins desktopchangeosdEnabled false)"
  setcfg Windows PerOutputVirtualDesktops true
  setcfg Plugins desktopchangeosdEnabled true
  n="$(vdm get-property count | awk '{print $2}')"
  if [ "$n" = 1 ]; then
    for i in 2 3 4; do vdm call createDesktop us $((i - 1)) "Desktop $i"; done
  fi
  busctl --user call org.kde.KWin /KWin org.kde.KWin reconfigure
fi

# nero-tiling's logic (GNOME and KDE share it), copied in as core/build.sh copies nero.js
logic=../nero-tiling/nero-tiling@LudaLunizz/logic.js
if [ -e "$logic" ]; then cp "$logic" nero-kwin/contents/code/logic.js; fi
[ -e nero-kwin/contents/code/logic.js ] || { echo "kde/install.sh: $logic not found (run it from the Nero repo)" >&2; exit 1; }

# unloaded only now: a failed build above leaves the running script alone
kwin unloadScript s nero >/dev/null || true
if [ -n "$upgrade" ]; then
  kpackagetool6 --type KWin/Script --upgrade nero-kwin >/dev/null
else
  kpackagetool6 --type KWin/Script --install nero-kwin >/dev/null
fi
kwriteconfig6 --file kwinrc --group Plugins --key neroEnabled true
kwin start >/dev/null
kwin isScriptLoaded s nero | grep -qx "b true" || { echo "kde/install.sh: installed, but KWin did not load it: journalctl --user -b | grep -i nero" >&2; exit 1; }
version="$(sed -n 's/.*"Version": "\(.*\)".*/\1/p' nero-kwin/metadata.json)"
if [ -n "$upgrade" ]; then
  echo "Nero for KDE $version installed: log out and in to run the new version (KWin keeps the old one until then)"
else
  echo "Nero for KDE $version installed and running"
fi
