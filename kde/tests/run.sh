#!/usr/bin/env bash
# Nero for KDE tests: every test-*.mjs and core-*-unit.mjs in node and in Qt's
# V4 (KWin's JS engine, through the small v4run harness built here), plus the
# core-*-diff.mjs checks of the JS core against the Rust core (needs the wasm
# from core/build.sh, or NERO_WASM=path).
#   kde/tests/run.sh       (CI=1: a skipped check fails the run)
set -euo pipefail
cd "$(dirname "$0")/../.."
fail=0
skip() { echo "SKIP $1"; if [ -n "${CI:-}" ]; then fail=1; fi; }
V4=kde/tests/.v4run
if [ ! -x "$V4" ] || [ kde/tests/v4run.cpp -nt "$V4" ]; then
  if pkg-config --exists Qt6Qml 2>/dev/null; then
    # shellcheck disable=SC2046 # the flags are meant to split into words
    g++ -O2 -fPIC kde/tests/v4run.cpp -o "$V4" $(pkg-config --cflags --libs Qt6Qml)
  else
    skip "V4: Qt6Qml development files not found (qt6-declarative-dev)"; V4=
  fi
fi
# nero-tiling's logic.js, as kde/install.sh copies it in
cp nero-tiling/nero-tiling@LudaLunizz/logic.js kde/nero-kwin/contents/code/logic.js
for t in kde/tests/test-*.mjs kde/tests/core-*-unit.mjs; do
  [ -e "$t" ] || continue
  r=$(node -e "import('./$t').then(m => console.log(m.main()))" 2>&1) || true
  case "$r" in OK*) echo "ok   node $t: $r" ;; *) echo "FAIL node $t: $r"; fail=1 ;; esac
  [ -n "$V4" ] || continue
  r=$("$V4" "$t" 2>&1) || true
  case "$r" in OK*) echo "ok   v4   $t: $r" ;; *) echo "FAIL v4   $t: $r"; fail=1 ;; esac
done
export NERO_WASM="${NERO_WASM:-nero-tiling/nero-tiling@LudaLunizz/nero_core.wasm}"
for t in kde/tests/core-*-diff.mjs; do
  [ -e "$t" ] || continue
  if [ ! -e "$NERO_WASM" ]; then skip "$t: no wasm at $NERO_WASM (run core/build.sh)"; continue; fi
  if node "$t" >/tmp/nero-kde-diff.log 2>&1; then echo "ok   diff $t: $(tail -1 /tmp/nero-kde-diff.log)"; else echo "FAIL diff $t:"; tail -5 /tmp/nero-kde-diff.log; fail=1; fi
done
exit $fail
