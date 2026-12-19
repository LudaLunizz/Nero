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
# Read as a module from stdin: `node --check file.js` lets syntax errors in ES modules through.
echo "== syntax of every .js file"
git -C .. ls-files -z '*.js' | while IFS= read -r -d '' f; do
    node --input-type=module --check < "../$f" || { echo "syntax error in $f"; exit 1; }
done
echo "all tests passed"
