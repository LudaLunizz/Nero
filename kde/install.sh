#!/usr/bin/env bash
# Install Nero for KDE Plasma (6.8 or newer, Wayland) for this user: the nero
# KWin script, switched on and (re)loaded at once, no re-login needed.
#   kde/install.sh            install or update
#   kde/install.sh --remove   switch off and remove
set -euo pipefail
cd "$(dirname "$0")"
command -v kpackagetool6 >/dev/null || { echo "kde/install.sh: kpackagetool6 not found (package kf6-kpackage / kpackagetool6)" >&2; exit 1; }
kwin() { busctl --user call org.kde.KWin /Scripting org.kde.kwin.Scripting "$@"; }

kwin unloadScript s nero >/dev/null || true
if [ "${1:-}" = --remove ]; then
  kwriteconfig6 --file kwinrc --group Plugins --key neroEnabled false
  kpackagetool6 --type KWin/Script --remove nero >/dev/null 2>&1 || true
  echo "Nero for KDE removed"
  exit 0
fi
if kpackagetool6 --type KWin/Script --show nero >/dev/null 2>&1; then
  kpackagetool6 --type KWin/Script --upgrade nero-kwin >/dev/null
else
  kpackagetool6 --type KWin/Script --install nero-kwin >/dev/null
fi
kwriteconfig6 --file kwinrc --group Plugins --key neroEnabled true
kwin start >/dev/null
kwin isScriptLoaded s nero | grep -qx "b true" || { echo "kde/install.sh: installed, but KWin did not load it: journalctl --user -b | grep -i nero" >&2; exit 1; }
echo "Nero for KDE $(sed -n 's/.*"Version": "\(.*\)".*/\1/p' nero-kwin/metadata.json) installed and running"
