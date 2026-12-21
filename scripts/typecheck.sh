#!/usr/bin/env bash
# Type-check the Python package with mypy --strict.
#
#   EUETS_MYPY=/path/to/venv/bin/mypy scripts/typecheck.sh
#
# mypy is not a dependency and is never installed into this repository. Make a venv anywhere outside it:
#   uv venv /tmp/euets-mypy && uv pip install --python /tmp/euets-mypy mypy
#   EUETS_MYPY=/tmp/euets-mypy/bin/mypy scripts/typecheck.sh
#
# Checks python/quant_cbam and python/tests. The target is Python 3.10, the lowest
# mypy accepts; the package itself runs on 3.9. The cache goes to a temporary folder, not the repository.
# Exit status: mypy's (0 when there is no error).
set -euo pipefail
cd "$(dirname "$0")/.."

mypy="${EUETS_MYPY:-}"
if [ -z "$mypy" ]; then
    echo "EUETS_MYPY is not set: give the path to a mypy in a venv outside this repository." >&2
    echo "  uv venv /tmp/euets-mypy && uv pip install --python /tmp/euets-mypy mypy" >&2
    echo "  EUETS_MYPY=/tmp/euets-mypy/bin/mypy scripts/typecheck.sh" >&2
    exit 2
fi
if [ ! -x "$mypy" ]; then
    echo "EUETS_MYPY=$mypy is not an executable mypy." >&2
    exit 2
fi
case "$(cd "$(dirname "$mypy")" && pwd)/" in
    "$(pwd)/"*) echo "EUETS_MYPY points inside the repository; use a venv outside it." >&2; exit 2 ;;
esac

cache="$(mktemp -d "${TMPDIR:-/tmp}/euets-mypy-cache.XXXXXX")"
trap 'rm -rf "$cache"' EXIT
MYPYPATH=python "$mypy" --strict --python-version 3.10 --cache-dir "$cache" -p quant_cbam "$@"
MYPYPATH=python "$mypy" --strict --python-version 3.10 --cache-dir "$cache" python/tests/test_quant_cbam.py python/tests/test_workflow.py python/tests/test_columns.py python/tests/test_prepared.py
