#!/usr/bin/env bash
# Build and install Nero Notes for this user:
#   ~/.local/bin/nero-notes, the nero-notes.service user unit (started now and at
#   login), and the nero-notes@LudaLunizz shell extension (the eye in the top bar).
#   ./install.sh --uninstall   remove them again (your notes stay)
# Notes live in ~/.local/share/nero-notes; this script never touches them.
set -Eeuo pipefail
trap 'echo "install.sh: failed at line $LINENO" >&2' ERR
cd "$(dirname "$(readlink -f "$0")")"
BIN="${XDG_BIN_HOME:-$HOME/.local/bin}"
UNITS="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
EXT="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell/extensions/nero-notes@LudaLunizz"

if [ "${1:-}" = --uninstall ]; then
  systemctl --user disable --now nero-notes.service 2>/dev/null || true
  gnome-extensions disable nero-notes@LudaLunizz 2>/dev/null || true
  rm -fv "$BIN/nero-notes" "$UNITS/nero-notes.service"
  rm -rf "$EXT"
  systemctl --user daemon-reload
  echo "Removed. Your notes in ~/.local/share/nero-notes are kept."
  exit 0
fi

cargo build --release -j "${JOBS:-9}" --manifest-path ../notes/Cargo.toml
TARGET="$(cargo metadata --format-version 1 --no-deps --manifest-path ../notes/Cargo.toml | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
mkdir -p "$BIN" "$UNITS"
# through a temp name: a running binary cannot be overwritten in place
install -m 0755 "$TARGET/release/nero-notes" "$BIN/.nero-notes.new"
mv -f "$BIN/.nero-notes.new" "$BIN/nero-notes"
install -m 0644 nero-notes.service "$UNITS/nero-notes.service"
systemctl --user daemon-reload
systemctl --user enable nero-notes.service

# the extension: staged next to the live folder, then swapped in by rename
# hidden names: GNOME reads every folder here, and a copy with the same uuid would clash
STAGE="$(dirname "$EXT")/.nero-notes@LudaLunizz.new-$$"
rm -rf "$STAGE"
cp -r nero-notes@LudaLunizz "$STAGE"
glib-compile-schemas "$STAGE/schemas"
if [ -d "$EXT" ]; then mv "$EXT" "$(dirname "$EXT")/.nero-notes@LudaLunizz.old-$(date +%s)"; fi
mv "$STAGE" "$EXT"
echo "Installed $BIN/nero-notes, nero-notes.service (enabled) and the extension."
echo "Start the notes: systemctl --user start nero-notes.service"
echo "The eye appears after the next login (then: gnome-extensions enable nero-notes@LudaLunizz)."
