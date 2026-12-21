#!/usr/bin/env bash
# Downloads the TLA+ tools into tools/: the TLC model checker (needs Java 11 to
# 21 to run) and the warpspec model checker (needs npm). Both are pinned: the
# jar by its SHA-256, warpspec by its version. What is already there is not
# downloaded again. Needs curl the first time.
#
#   scripts/fetch-tools.sh
#   -h, --help: print this.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
me=scripts/fetch-tools.sh
case "${1:-}" in
    "") ;;
    -h|--help) print_help "$me"; exit 0 ;;
    *) bad_usage "$me" "unknown argument: $1" ;;
esac

URL='https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar'
SHA256='936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88'

mkdir -p tools
jar=tools/tla2tools.jar
if [ ! -f "$jar" ]; then
    command -v curl > /dev/null 2>&1 || { echo "curl not found. It is needed once, to download $URL" >&2; exit 2; }
    # Each download has its own name, so two at once do not write to one file.
    part="$jar.part.$$"
    trap 'rm -f "$part"' EXIT
    curl --fail --silent --show-error --location --retry 3 -o "$part" "$URL"
    # Checked before it takes its place, so a bad download is fetched again next time.
    sha256_check "$part" "$SHA256"
    mv "$part" "$jar"
fi
sha256_check "$jar" "$SHA256"

# warpspec, a second and faster model checker, from the npm registry. Without npm it is
# left out, and scripts/check-engine.sh --tlc does every run with TLC.
WARPSPEC_VERSION=0.4.0
installed=$(sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p' tools/warpspec/node_modules/warpspec/package.json 2> /dev/null | head -1 || true)
if [ -x tools/warpspec/node_modules/.bin/warpspec ] && [ "$installed" = "$WARPSPEC_VERSION" ]; then
    echo "TLA+ tools ready in tools/: TLC 1.7.4 and warpspec $WARPSPEC_VERSION"
elif command -v npm > /dev/null 2>&1; then
    npm install --silent --no-audit --no-fund --prefix tools/warpspec "warpspec@$WARPSPEC_VERSION"
    echo "TLA+ tools ready in tools/: TLC 1.7.4 and warpspec $WARPSPEC_VERSION"
else
    echo "TLA+ tools ready in tools/: TLC 1.7.4. No npm, so no warpspec: use scripts/check-engine.sh --tlc"
fi
