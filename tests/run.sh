#!/usr/bin/env bash
# The tests that need GJS (run core/build.sh first: Nero Tiling loads the core).
# The logic itself is tested in Rust (cargo test in core/); these check what only
# GJS can: Nero Tiling's layout logic, the loader, the Registry.
set -euo pipefail
cd "$(dirname "$0")"
echo "== test-tiling-logic"; gjs -m test-tiling-logic.mjs
echo "== test-loader-version"; gjs -m test-loader-version.mjs
echo "== test-registry"; gjs -m test-registry.mjs
echo "== test-notes-run"; t=$(mktemp -d); XDG_CONFIG_HOME="$t" gjs -m test-notes-run.mjs; rm -rf "$t"
echo "== test-build-check"; ./test-build-check.sh
echo "all tests passed"
