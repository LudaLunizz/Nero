#!/usr/bin/env bash
# Build the Nero packages into dist/:
#   nero_<version>_<arch>.deb        (Debian, Ubuntu, Mint, Pop!_OS ...)
#   nero-<version>-1.<arch>.rpm      (Fedora, openSUSE, RHEL ...)
#   SHA256SUMS-packages.txt
#
#   packaging/build-packages.sh            both
#   packaging/build-packages.sh deb        only the .deb (needs dpkg-deb)
#   packaging/build-packages.sh rpm        only the .rpm (needs rpmbuild)
#
# Each package holds the nero command (/usr/bin/nero) and the four extensions
# that use the Rust core, system-wide in /usr/share/gnome-shell/extensions:
#   nero-keep-onscreen@LudaLunizz, nero-layout@LudaLunizz, nero-workspaces@LudaLunizz,
#   nero-tiling@LudaLunizz
# Not in it: nero-argos-split (the nero taskbar command puts that one in your
# home folder and takes it out again on undo).
#
# Needs Rust with the wasm32-unknown-unknown target, glib-compile-schemas
# (libglib2.0-bin / glib2) and objdump (binutils).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

KINDS=("$@")
[ ${#KINDS[@]} -gt 0 ] || KINDS=(deb rpm)
for k in "${KINDS[@]}"; do
  case "$k" in deb|rpm) ;; *) echo "usage: packaging/build-packages.sh [deb] [rpm]" >&2; exit 2 ;; esac
done

version_of() { sed -n 's/^version = "\(.*\)"$/\1/p' "$1" | head -1; }
VERSION="$(version_of cli/Cargo.toml)"
[ -n "$VERSION" ] || { echo "no version in cli/Cargo.toml" >&2; exit 1; }
[ "$VERSION" = "$(version_of core/Cargo.toml)" ] ||
  { echo "cli ($VERSION) and core ($(version_of core/Cargo.toml)) versions differ" >&2; exit 1; }
# the licence file names each built-in crate's version: it must match the lock
grep -oE '\b[a-z_]+ [0-9]+\.[0-9]+\.[0-9]+' packaging/THIRD-PARTY-LICENSES.txt |
  while read -r crate v; do
    grep -A1 -x "name = \"$crate\"" cli/Cargo.lock | grep -qx "version = \"$v\"" ||
      { echo "THIRD-PARTY-LICENSES.txt names $crate $v, cli/Cargo.lock has another version" >&2; exit 1; }
  done

case "$(uname -m)" in
  x86_64) DEB_ARCH=amd64 RPM_ARCH=x86_64 ;;
  aarch64) DEB_ARCH=arm64 RPM_ARCH=aarch64 ;;
  *) echo "no package architecture known for $(uname -m)" >&2; exit 1 ;;
esac

EXTS=(keep-onscreen/nero-keep-onscreen@LudaLunizz nero-layout/nero-layout@LudaLunizz nero-workspaces/nero-workspaces@LudaLunizz nero-tiling/nero-tiling@LudaLunizz)
SUMMARY="Window manager parts for GNOME Shell"
DESCRIPTION="Nero tiles windows into per-monitor layouts, keeps windows on screen, puts
every app window back where it was
after a login, and adds workspace tools, as GNOME Shell extensions with their
decisions made in a Rust core. Also holds the nero command."

# 1. the core (wasm + loader into the extension folders) and the nero command
core/build.sh
cargo build --release --locked --manifest-path cli/Cargo.toml -j "${NERO_JOBS:-9}"
CLI_TARGET="$(cargo metadata --manifest-path cli/Cargo.toml --format-version 1 --no-deps |
  python3 -c 'import sys, json; print(json.load(sys.stdin)["target_directory"])')"
BIN="$CLI_TARGET/release/nero"
[ -x "$BIN" ] || { echo "no nero binary at $BIN" >&2; exit 1; }

# 2. the file tree both packages install
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
TREE="$WORK/tree"
install -Dm755 "$BIN" "$TREE/usr/bin/nero"
for src in "${EXTS[@]}"; do
  uuid="$(basename "$src")"
  dest="$TREE/usr/share/gnome-shell/extensions/$uuid"
  for f in nero.js nero_core.wasm helpers.js metadata.json extension.js; do
    [ "$f" = helpers.js ] && [ "$uuid" = nero-tiling@LudaLunizz ] && continue  # Nero Tiling does not use helpers.js
    [ -f "$src/$f" ] || { echo "missing $src/$f" >&2; exit 1; }
  done
  mkdir -p "$dest/schemas"
  # the same files as the release zip: every .js, metadata.json, the wasm, the schema, a stylesheet
  install -m644 "$src"/*.js "$src/metadata.json" "$src/nero_core.wasm" "$dest/"
  if [ -f "$src/stylesheet.css" ]; then install -m644 "$src/stylesheet.css" "$dest/"; fi
  install -m644 "$src"/schemas/*.gschema.xml "$dest/schemas/"
  glib-compile-schemas --strict "$dest/schemas"
  chmod 644 "$dest/schemas/gschemas.compiled"
  grep -q "\"uuid\": \"$uuid\"" "$dest/metadata.json" || { echo "$uuid: uuid in metadata.json differs" >&2; exit 1; }
done
DOC="$TREE/usr/share/doc/nero"
install -Dm644 README.md "$DOC/README.md"
install -Dm644 LICENSE "$DOC/LICENSE"
install -Dm644 packaging/THIRD-PARTY-LICENSES.txt "$DOC/THIRD-PARTY-LICENSES.txt"
find "$TREE" -type d -exec chmod 755 {} +

# the newest glibc symbol the binary needs (it is built on the oldest system we target)
GLIBC="$(objdump -T "$TREE/usr/bin/nero" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -1)"
[ -n "$GLIBC" ] || { echo "cannot read the glibc version the binary needs" >&2; exit 1; }

mkdir -p dist
OUT=()

build_deb() {
  local root="$WORK/deb" name="nero_${VERSION}_${DEB_ARCH}.deb"
  cp -a "$TREE" "$root"
  # explicit modes: dpkg-deb refuses a DEBIAN folder made under a strict umask
  install -m644 "$DOC/LICENSE" "$root/usr/share/doc/nero/copyright"
  install -d -m755 "$root/DEBIAN"
  {
    echo "Package: nero"
    echo "Version: $VERSION"
    echo "Architecture: $DEB_ARCH"
    echo "Maintainer: LudaLunizz <33155561+LudaLunizz@users.noreply.github.com>"
    echo "Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)"
    echo "Depends: libc6 (>= $GLIBC), gnome-shell (>= 49)"
    echo "Section: gnome"
    echo "Priority: optional"
    echo "Homepage: https://github.com/LudaLunizz/Nero"
    echo "Description: $SUMMARY"
    sed 's/^/ /' <<<"$DESCRIPTION"
  } > "$root/DEBIAN/control"
  dpkg-deb --root-owner-group -Zxz --build "$root" "dist/$name" >/dev/null
  OUT+=("$name")
}

build_rpm() {
  local top="$WORK/rpm" name="nero-${VERSION}-1.${RPM_ARCH}.rpm" ext
  mkdir -p "$top"/{SPECS,RPMS,BUILD,BUILDROOT}
  {
    echo "Name: nero"
    echo "Version: $VERSION"
    echo "Release: 1"
    echo "Summary: $SUMMARY"
    echo "License: MIT"
    echo "URL: https://github.com/LudaLunizz/Nero"
    echo "Requires: gnome-shell >= 49"
    # the binary is already built and stripped: no debug package, no build-id links
    echo "%global debug_package %{nil}"
    echo "%global _build_id_links none"
    echo "%global __os_install_post %{nil}"
    echo
    echo "%description"
    echo "$DESCRIPTION"
    echo
    echo "%install"
    echo "cp -a '$TREE/.' %{buildroot}/"
    echo
    echo "%files"
    echo "/usr/bin/nero"
    for ext in "${EXTS[@]}"; do echo "/usr/share/gnome-shell/extensions/$(basename "$ext")"; done
    echo "%dir /usr/share/doc/nero"
    echo "%doc /usr/share/doc/nero/README.md"
    echo "%doc /usr/share/doc/nero/THIRD-PARTY-LICENSES.txt"
    echo "%license /usr/share/doc/nero/LICENSE"
  } > "$top/SPECS/nero.spec"
  # _rpmformat 4: rpm 6 would otherwise write v6 packages that rpm 4.x cannot read
  rpmbuild -bb --quiet --target "$RPM_ARCH" --define "_topdir $top" --define "_rpmformat 4" \
    "$top/SPECS/nero.spec"
  cp "$top/RPMS/$RPM_ARCH/$name" "dist/$name"
  OUT+=("$name")
}

for k in "${KINDS[@]}"; do "build_$k"; done
(cd dist && sha256sum "${OUT[@]}" > SHA256SUMS-packages.txt)
for f in "${OUT[@]}"; do echo "built dist/$f"; done
echo "sums  dist/SHA256SUMS-packages.txt"
