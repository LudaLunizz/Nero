#!/usr/bin/env bash
# Build a patched Tiling Shell 18.0 in ./build, and optionally install it.
#   ./tilingshell-patch/apply.sh            build only (build/tilingshell@ferrarodomenico.com)
#   ./tilingshell-patch/apply.sh --install  build, then copy over the installed extension
#                                           (the old copy is kept in
#                                           gnome-shell/extension-backups/<uuid>.bak-<date>,
#                                           outside extensions/: GNOME Shell would load
#                                           a copy left in there and report an error)
set -euo pipefail
cd "$(dirname "$0")/.."
URL=https://github.com/domferr/tilingshell/releases/download/18.0/tilingshell@ferrarodomenico.com.zip
SHA=eb0540c0ca2f4b2d724b60db8a9d35a7712610c8fee6f2d38fe5b30810f93493
UUID=tilingshell@ferrarodomenico.com
mkdir -p build
if [ ! -f build/upstream-18.0.zip ]; then
  # into a temp name first: a broken download never sits at the real name
  curl -fL -o build/upstream-18.0.zip.part "$URL"
  echo "$SHA  build/upstream-18.0.zip.part" | sha256sum -c -
  mv build/upstream-18.0.zip.part build/upstream-18.0.zip
fi
if ! echo "$SHA  build/upstream-18.0.zip" | sha256sum -c -; then
  rm -f build/upstream-18.0.zip   # the next run downloads it again
  exit 1
fi
rm -rf "build/$UUID"; mkdir "build/$UUID"
unzip -q build/upstream-18.0.zip -d "build/$UUID"
# --fuzz=0: a hunk that does not fit exactly is an error, never applied in the wrong place
patch -d "build/$UUID" -p1 --fuzz=0 --no-backup-if-mismatch < tilingshell-patch/tilingshell-18.0.patch
glib-compile-schemas "build/$UUID/schemas"
core/build.sh   # the Rust core (WebAssembly) + its loader into build/$UUID/utils
echo "built build/$UUID"
if [ "${1:-}" = --install ]; then
  SHELL_DATA="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell"
  DEST="$SHELL_DATA/extensions/$UUID"
  mkdir -p "$SHELL_DATA/extensions"   # a fresh user has no extensions folder yet
  # copy next to it first: a copy that fails (disk full) leaves the old copy in
  # place, never a half-copied extension that GNOME loads at the next login
  # (built in extension-backups: GNOME does not scan it, and it is on the same
  # file system, so the last mv is a rename)
  mkdir -p "$SHELL_DATA/extension-backups"
  NEW="$SHELL_DATA/extension-backups/.$UUID.nero-new"
  rm -rf "$NEW"
  if ! cp -r "build/$UUID" "$NEW"; then
    rm -rf "$NEW"
    echo "copy failed: $DEST left as it was" >&2
    exit 1
  fi
  if [ -d "$DEST" ]; then
    BAK="$SHELL_DATA/extension-backups/$UUID.bak-$(date +%Y%m%d-%H%M%S)"
    mv "$DEST" "$BAK"
    echo "old copy kept in $BAK"
  fi
  mv "$NEW" "$DEST"
  echo "installed to $DEST: log out and back in (Wayland) to load it"
fi
