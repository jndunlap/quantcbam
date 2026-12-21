#!/usr/bin/env bash
# The one check for the Python package (python/).
#
#   scripts/check-python.sh            # everything: lint, format, types, tests with coverage, Python 3.9
#   scripts/check-python.sh --quick    # lint, format and types only: seconds (the pre-commit hook runs this)
#
# The tools are not dependencies and are never installed into this repository. Make one venv anywhere outside it:
#   uv venv /tmp/euets-tools && uv pip install --python /tmp/euets-tools ruff mypy 'coverage>=7.10' hypothesis numpy pandas polars pyarrow
#   EUETS_TOOLS=/tmp/euets-tools scripts/check-python.sh
#
# Steps, stopping at the first failure:
#   1. Build the engine's library if anything under engine/crates is newer (scripts/build-python.sh).
#   2. ruff check and ruff format --check, with ruff.toml.
#   3. mypy --strict over quant_cbam (scripts/typecheck.sh).
#   4. The tests under coverage, with branches; fails under COVERAGE_FLOOR percent. ResourceWarning is an error.
#   5. The package's tests again under Python 3.9, the lowest it supports, with `uv` (EUETS_SKIP_PY39=1 skips this).
#
# scripts/install-hooks.sh installs this as a pre-commit (--quick) and pre-push (full) hook.
# Exit status: 0 when every step passed.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh

quick=0
case "${1:-}" in
    "") ;;
    --quick) quick=1 ;;
    -h | --help) print_help "$0"; exit 0 ;;
    *) bad_usage "$0" "unknown argument '$1'" ;;
esac

COVERAGE_FLOOR=90
root=$(pwd)

tools="${EUETS_TOOLS:-}"
if [ -z "$tools" ]; then
    echo "EUETS_TOOLS is not set: give the path to a venv outside this repository that has ruff, mypy, coverage and hypothesis." >&2
    echo "  uv venv /tmp/euets-tools && uv pip install --python /tmp/euets-tools ruff mypy 'coverage>=7.10' hypothesis numpy pandas polars pyarrow" >&2
    echo "  EUETS_TOOLS=/tmp/euets-tools scripts/check-python.sh" >&2
    exit 2
fi
tools=$(cd "$tools" && pwd)
case "$tools/" in
    "$root/"*) echo "EUETS_TOOLS points inside the repository; use a venv outside it." >&2; exit 2 ;;
esac
# A venv keeps its programs in bin, or in Scripts on Windows.
bin="$tools/bin"
[ -d "$bin" ] || bin="$tools/Scripts"
for tool in ruff mypy python; do
    [ -x "$bin/$tool" ] || { echo "$bin/$tool is missing: uv pip install --python $tools ruff mypy 'coverage>=7.10' hypothesis numpy pandas polars pyarrow." >&2; exit 2; }
done
py="$bin/python"

step() { printf '\n== %s\n' "$*"; }

if [ "$quick" = 0 ]; then
    step "engine library"
    case "$(uname -s)" in
        Darwin) lib=python/quant_cbam/libeuets_c.dylib ;;
        MINGW* | MSYS* | CYGWIN*) lib=python/quant_cbam/euets_c.dll ;;
        *) lib=python/quant_cbam/libeuets_c.so ;;
    esac
    if [ ! -f "$lib" ] || [ -n "$(find engine/crates engine/Cargo.lock -newer "$lib" -type f -print -quit)" ]; then
        scripts/build-python.sh
    else
        echo "$lib is newer than engine/crates: not rebuilt."
    fi
fi

step "ruff check"
"$bin/ruff" check
step "ruff format --check"
"$bin/ruff" format --check

step "mypy --strict"
EUETS_MYPY="$bin/mypy" scripts/typecheck.sh

[ "$quick" = 1 ] && { printf '\nQuick checks passed.\n'; exit 0; }

data="$(mktemp -d "${TMPDIR:-/tmp}/quant_cbam-coverage.XXXXXX")"
trap 'rm -rf "$data"' EXIT
export COVERAGE_FILE="$data/.coverage"
# Kept out of the repo. Python reads this file itself, so on Windows (Git Bash) the path must be
# the native D:/... form: Git Bash converts paths only in arguments and the environment.
native_root=$(pwd -W 2> /dev/null || pwd)
cat > "$data/coveragerc" << RC
[run]
branch = true
parallel = true
source = $native_root/python/quant_cbam
RC
export COVERAGE_RCFILE="$data/coveragerc"
cov=("$py" -W error::ResourceWarning -m coverage run)

step "python tests"
(cd python/tests && PYTHONPATH="$root/python" "${cov[@]}" -m unittest discover -s .)

step "benchmark and independent audit tests (optional dataframe checks when installed)"
PYTHONPATH="$root/python" "$py" -m unittest discover -s python/bench

step "coverage (floor $COVERAGE_FLOOR%)"
"$py" -m coverage combine --quiet
"$py" -m coverage report --skip-covered --sort=cover --fail-under="$COVERAGE_FLOOR"

if [ "${EUETS_SKIP_PY39:-0}" = 1 ]; then
    step "Python 3.9: skipped (EUETS_SKIP_PY39=1)"
else
    step "python tests under Python 3.9"
    command -v uv > /dev/null 2>&1 || { echo "uv not found: install it, or set EUETS_SKIP_PY39=1 to skip this step." >&2; exit 2; }
    py39=$(uv python find 3.9 2> /dev/null || true)
    [ -n "$py39" ] || { uv python install 3.9; py39=$(uv python find 3.9); }
    (cd python/tests && PYTHONPATH="$root/python" "$py39" -W error::ResourceWarning -m unittest discover -s .)
fi

printf '\nAll Python checks passed.\n'
