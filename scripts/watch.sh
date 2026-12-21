#!/usr/bin/env bash
# Watches the engine and checks each change as it is saved.
#   scripts/watch.sh
#
# A change under engine/tla/ runs `check-engine.sh --smoke`.
# A change under engine/crates/ runs the quick Rust tests.
# Each run prints one line: ok or FAILED, what ran, and how long it took. A
# failure is followed by the end of its output.
#
# Uses watchexec when it is installed. Otherwise it looks at the files' times
# twice a second. Stop it with Ctrl-C.
#
#   scripts/watch.sh --once   check what changed since the last look, and return.
#                             This is what watchexec is given to run.
#   -h, --help: print this.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
me=scripts/watch.sh
once=no
while [ $# -gt 0 ]; do
    case "$1" in
        -h|--help) print_help "$me"; exit 0 ;;
        --once) once=yes ;;
        *) bad_usage "$me" "unknown argument: $1" ;;
    esac
    shift
done

state=engine/target/watch
stamp=$state/stamp
mkdir -p "$state"

# run WHAT COMMAND...: one line for the run, and its output if it failed.
run() {
    local what=$1 start status=0
    shift
    start=$(now)
    "$@" > "$state/output.txt" 2>&1 || status=$?
    if [ "$status" -eq 0 ]; then
        echo "$(date +%H:%M:%S) $OK      $what  $(elapsed "$start")s"
    else
        echo "$(date +%H:%M:%S) $FAILED  $what  $(elapsed "$start")s"
        tail -30 "$state/output.txt" | sed 's/^/    /'
    fi
}

# Checks whatever changed since the last look.
once() {
    local changed file tla=no rust=no
    # The next look starts from the moment this one began, so a save during a run is not lost.
    touch "$stamp.next"
    changed=$(find engine/tla engine/crates -type f -newer "$stamp" 2> /dev/null || true)
    mv "$stamp.next" "$stamp"
    [ -n "$changed" ] || return 0
    while IFS= read -r file; do
        case "$file" in
            engine/crates/*) rust=yes ;;
            engine/tla/*_TTrace_*|engine/tla/states/*) ;;
            engine/tla/*) tla=yes ;;
        esac
    done <<< "$changed"
    if [ "$tla" = yes ]; then run "smoke" scripts/check-engine.sh --smoke
    elif [ "$rust" = yes ]; then run "quick Rust tests" sh -c 'cd engine && cargo test'
    fi
    # A smoke run includes the quick Rust tests, so a change to both runs them once.
}

if [ "$once" = yes ]; then
    [ -f "$stamp" ] || touch "$stamp"
    once
    exit 0
fi

touch "$stamp"
if command -v watchexec > /dev/null 2>&1; then
    echo "watching engine/tla and engine/crates with watchexec"
    exec watchexec --postpone --watch engine/tla --watch engine/crates -- scripts/watch.sh --once
fi
echo "watching engine/tla and engine/crates (looking twice a second; install watchexec to react at once)"
trap 'echo; exit 0' INT
while :; do
    once
    sleep 0.5
done
