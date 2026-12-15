#!/bin/sh
# The whole build, in one script rather than a chain of npm scripts, because both steps
# need cargo on PATH and PATH does not cross a process boundary: as two `npm run` lines
# each would need its own bootstrap, and the second would pay for it again.
#
# Run it through npm (`npm run build`) or directly; `node_modules/.bin` goes on PATH
# either way, which is where the pinned wasm-pack lives.
set -eu

# Resolved from the script's own path, so the script works when npm runs it and when a
# person runs it. `cd` prints the directory when CDPATH is set, and that would land in
# the variable, so its output goes away.
here=$(dirname -- "$0")
here=$(cd -- "$here" >/dev/null && pwd)
cd "$here/.."
PATH="$PWD/node_modules/.bin:$PATH"
# shellcheck source=scripts/rust.sh
. "$here/rust.sh"

# The module first: the generator refuses to write pages that link a file which does not
# exist, so building it second would only move the error to the end of the run.
wasm-pack build site --release --target web --out-dir pkg --out-name web_store --locked

cargo run --release --locked --bin site-build -- --out "${1:-dist}"
node scripts/language-routes.mjs "${1:-dist}"
