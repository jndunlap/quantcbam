#!/usr/bin/env bash
# Installs git hooks that run the Python and C++ checks.
#
#   EUETS_TOOLS=/tmp/euets-tools scripts/install-hooks.sh
#
# pre-commit: scripts/check-python.sh --quick (ruff, format, mypy: seconds), when a staged file is Python;
#             scripts/check-cpp.sh --quick (the C++17 tests: seconds), when one is under cpp/ or euets-c.
# pre-push:   scripts/check-python.sh (adds the tests, coverage and Python 3.9: a few minutes),
#             then scripts/check-cpp.sh (C++20, sanitizers, the C header, the shared library).
# The hooks remember the EUETS_TOOLS given here. Run it again to change it. Skip a hook once with `git commit --no-verify`.
# An existing hook that this script did not write is kept, and the script stops.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
case "${1:-}" in -h | --help) print_help "$0"; exit 0 ;; "") ;; *) bad_usage "$0" "unknown argument '$1'" ;; esac

tools="${EUETS_TOOLS:-}"
[ -n "$tools" ] || { echo "Set EUETS_TOOLS to the tools venv first; see scripts/check-python.sh --help." >&2; exit 2; }
tools=$(cd "$tools" && pwd)
hooks=$(git rev-parse --git-path hooks)
mkdir -p "$hooks"
marker="# written by scripts/install-hooks.sh"

write_hook() {
    local name=$1 body=$2 file="$hooks/$1"
    if [ -f "$file" ] && ! grep -q "$marker" "$file"; then
        echo "$file exists and was not written by this script: not replaced." >&2
        exit 1
    fi
    printf '#!/usr/bin/env bash\n%s\nset -euo pipefail\nexport EUETS_TOOLS=%q\n%s\n' "$marker" "$tools" "$body" > "$file"
    chmod +x "$file"
    echo "$file"
}

write_hook pre-commit 'staged=$(git diff --cached --name-only --diff-filter=ACMR)
if printf "%s\n" "$staged" | grep -qE "\.pyi?$|^ruff\.toml$"; then scripts/check-python.sh --quick; fi
if printf "%s\n" "$staged" | grep -qE "^cpp/|^engine/crates/euets-c/"; then scripts/check-cpp.sh --quick; fi'
write_hook pre-push 'scripts/check-python.sh
exec scripts/check-cpp.sh'
