#!/usr/bin/env bash
# One fixed replay per method. Use --library to profile QC separately.
set -euo pipefail
cd "$(dirname "$0")/.."
python="${PYTHON:-python3}"
export PYTHONPATH="$PWD/python${PYTHONPATH:+:$PYTHONPATH}"
if [[ "${1:-}" == --primitives ]]; then shift; exec "$python" python/bench/primitives.py "$@"; fi
if [[ "${1:-}" == --audit ]]; then shift; exec "$python" python/bench/audit.py "$@"; fi
if ! "$python" -c 'import numpy, polars' 2>/dev/null; then
    echo "Use a benchmark environment with NumPy and Polars. See python/bench/README.md." >&2
    exit 2
fi
if ! "$python" -c 'import quant_cbam' 2>/dev/null; then
    echo "Build the local library first with scripts/build-python.sh." >&2
    exit 2
fi
export POLARS_MAX_THREADS="${POLARS_MAX_THREADS:-8}"
case "${1:-}" in
    --functions) shift; exec "$python" python/bench/functions.py "$@" ;;
    --numpy) shift; exec "$python" python/bench/numpy_replay.py "$@" ;;
    --paired) shift; exec "$python" python/bench/paired.py "$@" ;;
    --scan) shift; exec "$python" python/bench/holding.py "$@" ;;
    --replay) shift ;;
    *)
        # Keep existing one-off scan commands with scan-specific flags working.
        for arg in "$@"; do
            case "$arg" in
                --case|--case=*|--prepared|--loop|--sorted|--json)
                    exec "$python" python/bench/holding.py "$@" ;;
            esac
        done ;;
esac
exec "$python" python/bench/replay.py "$@"
