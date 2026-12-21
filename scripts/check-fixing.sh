#!/usr/bin/env bash
# Checks the CBAM fixing rule: the TLA+ model engine/tla/Fixing.tla and
# FixingInForce.tla, and euets-fixing against it. Runs on macOS (Bash 3.2) and Linux. Needs java (11 to 21), cargo, gzip and python3.
#
#   scripts/check-fixing.sh            every check
#   scripts/check-fixing.sh --write    every check, and write again what the model gives:
#                                      engine/crates/euets-fixing/tests/data/fixing_model_cases.json.gz and
#                                      engine/tla/fixing-state-counts.txt
#   scripts/check-fixing.sh --large    also the two runs at larger bounds (FixingYearEndLarge.cfg,
#                                      FixingQuarterEndLarge.cfg): minutes, not seconds
#   -h, --help: print this.
#   CBAM_NO_CACHE=1 bypasses the content-addressed model cache.
#   JOBS=N in the environment: run N model checker runs at a time (default 4).
#
# What it checks:
#   1. engine/tla/FixingCalendar.tla is what engine/tools/fixing_calendar.py writes
#   2. TLC: every engine/tla/Fixing*.cfg comes out as its first line says. "Expected:
#      no error" must find no error and exactly the number of distinct states in
#      engine/tla/fixing-state-counts.txt; any other must violate the one invariant it lists
#   3. TLC dumps every market within the FixingCases*.cfg bounds with its outcomes;
#      engine/tools/fixing_cases.py turns them into the cases file, which must be
#      identical after decompression to the JSON in engine/crates/euets-fixing/tests/data
#   4. euets-fixing against every one of those cases, and against the Commission
#      holiday intervals of tests/holidays.py
# No check writes to a file the repository keeps, except --write.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
root=$PWD
me=scripts/check-fixing.sh

write=no large=no
while [ $# -gt 0 ]; do
    case "$1" in
        -h|--help) print_help "$me"; exit 0 ;;
        --write) write=yes ;;
        --large) large=yes ;;
        *) bad_usage "$me" "unknown argument: $1" ;;
    esac
    shift
done

command -v python3 > /dev/null 2>&1 || { echo "python3 not found." >&2; exit 2; }
major=$(java_major)
if [ -z "$major" ] || [ "$major" -lt 11 ]; then
    echo "java ${major:-not found}. TLC needs Java 11 to 21 on the PATH." >&2; exit 2
fi
started=$(now)
JOBS=${JOBS:-4}
jobs=$(jobs_wanted)
work=$(temp_dir)
cleanup() { stop_jobs; rm -rf "$work"; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
scripts/fetch-tools.sh > /dev/null
jar="$root/tools/tla2tools.jar"
counts="$root/engine/tla/fixing-state-counts.txt"
cases_kept="$root/engine/crates/euets-fixing/tests/data/fixing_model_cases.json.gz"
failed=0
fail() { echo "$FAILED: $*"; failed=$((failed + 1)); }

# 1. The calendar.
if python3 -B engine/tools/fixing_calendar.py --check; then echo "$OK: FixingCalendar.tla is what fixing_calendar.py writes"
else fail "FixingCalendar.tla is stale"; fi


# 2 and 3. The model checker runs, $jobs at a time, one worker each.
cd engine/tla
names=() pids=()
tlc() { # name module
    local name=$1 module=$2
    while [ "$(jobs -rp | wc -l)" -ge "$jobs" ]; do wait_any; done
    python3 -B ../tools/fixing_tlc.py "$work" "$jar" "$module" "$name" &
    names+=("$name")
}
runs=()
for cfg in Fixing*.cfg; do
    name=${cfg%.cfg}
    case "$name" in
        FixingCases*) continue ;;
        *Large) [ "$large" = yes ] || continue ;;
    esac
    case "$name" in FixingTiming*) module=FixingTiming.tla ;; FixingInForceCases*) module=FixingInForceCases.tla ;; FixingInForce*) module=FixingInForce.tla ;; FixingLastWeek*) module=FixingLastWeek.tla ;; *) module=FixingMC.tla ;; esac
    runs+=("$name")
    tlc "$name" "$module"
done
for name in IceCalendar IceCalendarSpecWords IceCalendarTableEnd RuleVersions; do
    runs+=("$name")
    case "$name" in RuleVersions) tlc "$name" RuleVersions.tla ;; *) tlc "$name" IceCalendarMC.tla ;; esac
done
case_runs=()
for cfg in FixingCases*.cfg; do
    name=${cfg%.cfg}
    case_runs+=("$name")
    tlc "$name" FixingCases.tla
done
wait
hits=$(find "$work" -name '*.hit' | wc -l | tr -d ' ')
echo "TLC: $hits of ${#names[@]} runs cached, $(elapsed "$started")s"
for name in "${names[@]}"; do
    [ -s "$work/$name.txt" ] || { echo "$name produced no TLC log" >&2; exit 1; }
done

# The last count TLC prints, or "violated NAME".
found_in() {
    if grep -q "No error has been found" "$1"; then
        grep -E '^[0-9]+ states generated, [0-9]+ distinct states found, 0 states left on queue' "$1" | tail -1 \
            | sed -E 's/^[0-9]+ states generated, ([0-9]+) distinct.*/\1/'
    else
        # A property of the constants alone is judged before any state: "The invariant of X is equal to FALSE".
        sed -n -E -e 's/.*Invariant ([A-Za-z0-9_]+) is violated.*/violated \1/p' \
            -e 's/.*The invariant of ([A-Za-z0-9_]+) is equal to FALSE.*/violated \1/p' "$1" | head -1
    fi
}
: > "$work/counts.txt"
total=0
for name in "${runs[@]}"; do
    out="$work/$name.txt" found=$(found_in "$work/$name.txt")
    what=$(sed -n '1s/^\\\* *//p' "$name.cfg")
    if grep -q "Expected: no error" "$name.cfg"; then
        case "$found" in
            ""|violated*) fail "$name: $what"; tail -25 "$out"; continue ;;
        esac
        total=$((total + found))
        printf '%s\t%s\n' "$name" "$found" >> "$work/counts.txt"
        expected=$(awk -F'\t' -v k="$name" '$1 == k { print $2 }' "$counts" 2> /dev/null || true)
        if [ "$write" = yes ] || [ "$found" = "$expected" ]; then echo "$OK: $name, $found states: $what"
        elif [ -z "$expected" ]; then fail "$name: no count in $counts. Run with --write."
        else fail "$name: $found states, expected $expected: $what"; fi
    else
        want=$(awk '/^INVARIANTS/ { on = 1; next } on && NF { print $1 }' "$name.cfg")
        if [ "$(echo "$want" | wc -l)" -ne 1 ]; then fail "$name lists more than one invariant to violate"; continue; fi
        if [ "$found" = "violated $want" ]; then echo "$OK: $name: $what"
        else fail "$name: expected $want to be violated, found '${found:-no result}'"; tail -25 "$out"; fi
    fi
done
pairs=()
for name in "${case_runs[@]}"; do
    found=$(found_in "$work/$name.txt")
    case "$found" in
        ""|violated*) fail "$name: the cases run did not finish without error"; tail -25 "$work/$name.txt"; continue ;;
    esac
    total=$((total + found))
    echo "$OK: $name, $found markets dumped"
    pairs+=("$work/$name.gz")
done
cd "$root"
if [ "$write" = yes ] && [ "$failed" -eq 0 ]; then
    { echo "# Distinct states of each fixing model run that must find no error."
      echo "# Written by scripts/check-fixing.sh --write. A change here means the model or its bounds changed."
      grep -v Large "$work/counts.txt" || true
      if [ -f "$counts" ]; then grep Large "$counts" || true; fi
      if [ "$large" = yes ]; then grep Large "$work/counts.txt" || true; fi; } > "$work/counts.new"
    awk '!seen[$0]++' "$work/counts.new" > "$counts"
    echo "$OK: wrote engine/tla/fixing-state-counts.txt"
fi

if [ "${#pairs[@]}" -eq "${#case_runs[@]}" ]; then
    if python3 -B engine/tools/fixing_cases.py --combine "$work/cases.json.gz" "${pairs[@]}" > "$work/cases.txt"; then
        if [ "$write" = yes ] && [ "$failed" -eq 0 ]; then
            cp "$work/cases.json.gz" "$cases_kept"; echo "$OK: wrote engine/crates/euets-fixing/tests/data/fixing_model_cases.json.gz"
        # The gzip OS byte varies across Python versions. Check archive integrity
        # and compare every byte of the original JSON, including whitespace.
        elif gzip -dc "$cases_kept" > "$work/expected.json" &&
             gzip -dc "$work/cases.json.gz" | cmp -s - "$work/expected.json"; then
            echo "$OK: the cases file is what TLC gives ($(sed 's/^wrote [^:]*: //' "$work/cases.txt"))"
        else
            fail "engine/crates/euets-fixing/tests/data/fixing_model_cases.json.gz is not what TLC gives. If the model changed on purpose: --write"
        fi
    else
        cat "$work/cases.txt"; fail "engine/tools/fixing_cases.py could not read TLC's dump"
    fi
fi

# The small tables TLC writes for the price in force and the last week of the quarter.
for name in FixingInForceCases FixingInForceCasesRoll FixingInForceCasesAsIf FixingLastWeek FixingTiming; do
    kept="engine/crates/euets-fixing/tests/data/$name.tsv"
    if [ ! -f "$work/$name.tsv" ]; then fail "$name: TLC wrote no table"
    elif [ "$write" = yes ] && [ "$failed" -eq 0 ]; then cp "$work/$name.tsv" "$kept"; echo "$OK: wrote $kept"
    elif cmp -s "$work/$name.tsv" "$kept"; then echo "$OK: $kept is what TLC gives"
    else fail "$kept is not what TLC gives. If the model changed on purpose: --write"; fi
done

# Verify that the current frozen ICE table and calendar invariants detect bad inputs.
python3 -B engine/tools/break_calendar.py || fail "calendar mutations"

# 4. The library against the model.
if (cd engine && cargo test --locked -p euets-fixing --test tlc_cases -- --include-ignored --nocapture) > "$work/rust.txt" 2>&1; then
    for line in "TLC markets matched" "publication and price in force" "last week of the quarter"; do
        grep "$line" "$work/rust.txt" || fail "missing Rust comparison: $line"
    done
else
    tail -40 "$work/rust.txt"; fail "Rust fixing comparison"
fi

if [ "$failed" -ne 0 ]; then
    echo "$failed fixing check(s) $FAILED after $(elapsed "$started")s"
    exit 1
fi
echo "fixing checks passed: $total distinct states in all, $(elapsed "$started")s"
