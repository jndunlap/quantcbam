#!/usr/bin/env bash
# Checks the CBAM certificate account and the fixing. Runs on macOS (Bash 3.2) and Linux.
#
#   scripts/check-engine.sh                  full checks. Needs java (11 to 21), npm, python3 and cargo.
#   scripts/check-engine.sh --deep           add larger account and progress bounds
#   scripts/check-engine.sh --tlc            TLC only. Skip warpspec-only runs. Needs no npm.
#   scripts/check-engine.sh --fast           the checks that need no model checker. Needs python3 and cargo.
#   scripts/check-engine.sh --smoke          account and prepared replay models plus Rust tests. Needs Java.
#   scripts/check-engine.sh --record-states  full checks, and rewrite engine/tla/state-counts.txt and smoke-counts.txt (also deep-counts.txt with --deep)
#   --no-cache, with any of these: run everything again, and keep nothing for the next run.
#   -h, --help: print this.
#   JOBS=N in the environment: use N processors (default: all of them).
#
# What it checks:
#   1. the scenario file and its TLA+ transcription are what their scripts write
#   2. the model reproduces every scenario step
#   3. the properties hold for every ordering within small bounds (the account under 8 settings,
#      and the rounding setting with odd emissions), and progress under the fairness stated
#   4. the questions the reference puts to the model checker come out as recorded there
#   5. the Rust code: scenarios, random runs, the obligation functions against the account, and
#      the same reachable states and transitions as the model; the public functions against
#      every case of AccountCases.tla, whose file must be what the model gives (--smoke too)
#   6. each of a list of deliberate mistakes in the Rust code fails the tests (the account
#      machine, and the rules of each public function), and each mistake
#      planted in the model fails a property, a replay or a count (--deep also: each Rust
#      mistake fails the comparison with the model alone)
#   7. the fixing against TLC (scripts/check-fixing.sh)
# --fast does 1 and 5 without the model comparison. --smoke does one small run and 5 without
# the comparison. No check writes to a file the repository keeps, except --record-states.
#
# Two model checkers. warpspec is the fast one and does every run it can. TLC does the
# scenario replay and the comparison with the Rust code. --tlc gives every supported run to
# TLC as a second opinion on warpspec.
#
# A run that must find no error must also find exactly the number of states recorded in
# engine/tla/state-counts.txt (smoke-counts.txt for a smoke run), whichever checker ran it.
#
# What has passed is not done again until something it depends on changes, kept in
# engine/target/check-cache/ under a SHA-256 of what it read. `cargo clean` empties it.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
root=$PWD
me=scripts/check-engine.sh

tier="" deep=no cache=yes record=no checker=warpspec
set_tier() {
    [ -z "$tier" ] || [ "$tier" = "$1" ] || bad_usage "$me" "--$tier and --$1 are different tiers. Give one."
    tier=$1
}
while [ $# -gt 0 ]; do
    case "$1" in
        -h|--help) print_help "$me"; exit 0 ;;
        --fast) set_tier fast ;;
        --tlc) checker=tlc ;;
        --deep) deep=yes ;;
        --smoke) set_tier smoke ;;
        --no-cache) cache=no ;;
        --record-states) record=yes cache=no ;;
        *) bad_usage "$me" "unknown argument: $1" ;;
    esac
    shift
done
tier=${tier:-full}
if [ "$record" = yes ] && [ "$tier" != full ]; then
    bad_usage "$me" "--record-states records every run, so it goes with neither --fast nor --smoke"
fi
if [ "$deep" = yes ] && [ "$tier" != full ]; then
    bad_usage "$me" "--deep adds larger bounds to the full checks"
fi
if [ "$record" = yes ] && [ "$checker" = tlc ]; then
    bad_usage "$me" "--record-states needs warpspec too, because --tlc skips some properties"
fi
# The comparison with the models keeps the model checker's graphs under the same rule.
[ "$cache" = yes ] || export CBAM_NO_CACHE=1

for tool in python3 cargo; do
    command -v "$tool" > /dev/null 2>&1 || { echo "$tool not found. Every check needs python3 and cargo on the PATH." >&2; exit 2; }
done
started=$(now)
jobs=$(jobs_wanted)
work=$(temp_dir)
cleanup() { stop_jobs; rm -rf "$work"; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir "$work/out" "$work/cfg" "$work/meta" "$work/step" "$work/tmp"
cache_dir="$root/engine/target/check-cache"
[ "$cache" = no ] || mkdir -p "$cache_dir"
jar="$root/tools/tla2tools.jar"
failed=0

# progress TEXT: what is going on now, on one line that the next overwrites.
# Only when a person is watching: nothing is printed to a file or a pipe.
progress() {
    if [ -t 2 ]; then printf '\r\033[K%s' "$*" >&2
    elif [ -n "${CI:-}" ] && [ -n "$*" ]; then printf '%s\n' "$*" >&2  # CI logs name each run
    fi
}

# TLC 1.7.4 needs Java 11 or later, and is known to work up to Java 21. On
# Java 25 it has been seen to print "ArithmeticException: division by zero"
# after a run that had finished. Asked only when a TLC run may be about to start.
java_checked=no
need_java() {
    local major
    [ "$java_checked" = no ] || return 0
    major=$(java_major)
    if [ -z "$major" ]; then
        echo "java not found. TLC needs Java 11 to 21 on the PATH." >&2
        echo "(On macOS, /usr/bin/java is only a placeholder until a JDK is installed.)" >&2
        exit 2
    fi
    if [ "$major" -lt 11 ]; then
        echo "java is version $major. TLC needs Java 11 to 21." >&2
        exit 2
    fi
    if [ "$major" -gt 21 ]; then
        echo "note: java is version $major. TLC is known to work on Java 11 to 21. On Java 25 it has" >&2
        echo "      printed 'ArithmeticException: division by zero' after a finished run, now and then." >&2
        echo "      If a TLC run fails for no reason of its own, put Java 21 first on the PATH." >&2
    fi
    java_checked=yes
}
# java_hint FILE: after a failure, says so if the output shows that fault of the newer Javas.
java_hint() {
    if grep -q 'ArithmeticException' "$1" 2> /dev/null; then
        echo "(That ArithmeticException is a fault of TLC on Java later than 21, not of the model. Use Java 21.)"
    fi
}

# ---- steps that are not model checker runs ---------------------------------

# step NAME COMMAND...: runs the command from engine/, keeps its output, and
# notes whether it passed and how long it took. Never stops the script. The
# command's temporary files go under $work, and so go when this script ends,
# however it ends.
step() {
    local name=$1 start status=0
    shift
    start=$(now)
    (cd "$root/engine" && export TMPDIR="$work/tmp" && "$@") > "$work/step/$name.txt" 2>&1 || status=$?
    echo "$status $(elapsed "$start")" > "$work/step/$name.status"
    return "$status"
}

# What a Rust build depends on besides its files: the compiler, cargo, and
# what the environment and cargo's configuration files tell them.
rust_setup() {
    local dir=$root/engine file
    (cd "$dir" && rustc -vV && cargo -V) || return 1
    env | LC_ALL=C grep -E '^(CARGO|RUST|TLA2TOOLS_JAR)' | LC_ALL=C sort || true
    while :; do
        for file in "$dir/.cargo/config" "$dir/.cargo/config.toml"; do
            [ ! -f "$file" ] || { echo "$file"; cat "$file"; }
        done
        [ "$dir" != / ] || break
        dir=$(dirname "$dir")
    done
    for file in "${CARGO_HOME:-$HOME/.cargo}/config" "${CARGO_HOME:-$HOME/.cargo}/config.toml"; do
        [ ! -f "$file" ] || { echo "$file"; cat "$file"; }
    done
}

# key_of EXTRA PATH...: prints the key of a step that builds the Rust code and
# reads the paths (from the repository root). Prints nothing when it cannot
# tell, and a step with no key is run every time.
rust_inputs="engine/Cargo.toml engine/Cargo.lock engine/crates scripts/check-engine.sh scripts/lib.sh"
key_of() {
    local extra=$1 setup tree
    shift
    setup=$(rust_setup 2> /dev/null) || return 0
    # shellcheck disable=SC2086  # rust_inputs is a list of names without spaces
    tree=$(cd "$root" && sha256_tree $rust_inputs "$@" 2> /dev/null) || return 0
    printf '%s\n%s\n%s\n' "$extra" "$setup" "$tree" | sha256_of /dev/stdin
}
# The comparison reads TLC's jar from tools/. Pointed at another jar, it is run every time.
# key_tla_of EXTRA PATH...: the key of a step that reads only the paths, not the Rust code:
# a change to the Rust does not run it again.
key_tla_of() {
    local extra=$1 tree
    shift
    tree=$(cd "$root" && sha256_tree scripts/check-engine.sh scripts/lib.sh "$@" 2> /dev/null) || return 0
    printf '%s\n%s\n' "$extra" "$tree" | sha256_of /dev/stdin
}
key_comparison() { [ -n "${TLA2TOOLS_JAR:-}" ] || key_of "$deep $warpspec_version" engine/tla "$jar"; }
key_mistakes() { key_of "$(python3 -V 2>&1)" engine/scenarios engine/tools; }
key_account_cases() { key_tla_of "$(python3 -V 2>&1) $warpspec_version" engine/tla engine/tools/account_cases.py engine/crates/euets-fixing/tests/data/account_model_cases.json.gz; }
key_primitive_mistakes() { key_of "$(python3 -V 2>&1)" engine/scenarios engine/tools/break_primitives.py; }
key_model_mistakes() { key_of "$(python3 -V 2>&1)" engine/scenarios engine/tools engine/tla "$jar"; }
key_spec_mistakes() { key_tla_of "$(python3 -V 2>&1) $warpspec_version" engine/tla engine/tools/break_specs.py "$jar"; }
key_liveness_mistakes() { [ "$checker" = tlc ] || key_tla_of "$(python3 -V 2>&1) $warpspec_version" engine/tla engine/tools/break_liveness.py; }

# step_cached NAME COMMAND...: as step, but a pass is kept under key_NAME and
# not run again while that key stays the same. What it printed is kept too,
# for the report. It is kept only if the key is the same after the run as
# before, so a file saved in the middle of a run costs a second run and can
# never be taken for checked.
step_cached() {
    local name=$1 key="" mark
    shift
    [ "$cache" = no ] || key=$("key_$name")
    mark="$cache_dir/$name-$key"
    if [ -n "$key" ] && [ -f "$mark" ]; then
        cp "$mark" "$work/step/$name.txt"
        echo "0 0 cached" > "$work/step/$name.status"
        return 0
    fi
    step "$name" "$@" || return
    if [ -n "$key" ] && [ "$("key_$name")" = "$key" ]; then
        cp "$work/step/$name.txt" "$mark.$$" && mv "$mark.$$" "$mark"
    fi
}

# report NAME WHAT [SHOW]: prints the outcome of a step. SHOW is a pattern of
# lines of its output to print when it passed.
report() {
    local name=$1 what=$2 show=${3:-} status seconds cached
    if [ ! -f "$work/step/$name.status" ]; then
        echo "not run: $what, because an earlier check failed"
        return 0
    fi
    read -r status seconds cached < "$work/step/$name.status"
    if [ "$status" -eq 0 ]; then
        [ -z "$show" ] || grep -E -o "$show" "$work/step/$name.txt" || true
        if [ -n "$cached" ]; then echo "$OK: $what (cached)"; else echo "$OK: $what (${seconds}s)"; fi
    else
        echo "$FAILED: $what"
        tail -40 "$work/step/$name.txt"
        java_hint "$work/step/$name.txt"
        failed=$((failed + 1))
    fi
}

# The scenario files and their transcriptions are written again, by a copy of
# their scripts, into a directory of their own, and compared with the ones
# here. The scripts write beside themselves, so the ones here are never run
# and nothing here is touched: a file edited by hand is found, not replaced.
generated_files() {
    local to="$work/generated" file bad=0
    mkdir -p "$to/tools" "$to/scenarios" "$to/tla" && cp tools/*.py "$to/tools/" || return 1
    (python3 -B "$to/tools/make_account_scenarios.py" && python3 -B "$to/tools/account_scenarios_to_tla.py") > "$to/account.txt" 2>&1 \
        || { cat "$to/account.txt"; echo "the scripts that write the account scenarios failed"; return 1; }
    for file in scenarios/account.json tla/AccountScenarioData.tla; do
        [ -f "$to/$file" ] || { echo "the scripts did not write $file"; bad=1; continue; }
        if ! diff -u --label "engine/$file, here" --label "engine/$file, as written" "$file" "$to/$file" > "$to/diff.txt" 2>&1; then
            echo "engine/$file is not what its script writes (- here, + written):"
            head -20 "$to/diff.txt"
            bad=1
        fi
    done
    [ "$bad" -eq 0 ] || {
        echo "Nothing was changed. To write them again, from engine/:"
        echo "  python3 tools/make_account_scenarios.py && python3 tools/account_scenarios_to_tla.py"
        return 1
    }
}
quick_tests() { cargo test; }
# Each graph must be seen to have been compared, so a comparison that was filtered out or
# renamed away does not pass: the account under 8 settings, both ways of rounding, with
# separate bases and with two price keys (12), at the small bounds of engine/tla/Cmp*.cfg,
# written by warpspec: seconds. --deep compares at the bounds the properties are checked at
# (CBAM_GRAPHS=large) and adds the four years over which a lot expires (13): minutes.
comparisons=12
graphs=small
[ "$deep" != yes ] || { comparisons=13; graphs=large; }
same_graph='same graph: [0-9]+ states, [0-9]+ transitions'
comparison() {
    local found
    local dumper=warpspec
    [ "$checker" != tlc ] || dumper=tlc  # --tlc: TLC writes the graphs, as a second opinion
    CBAM_GRAPHS=$graphs CBAM_GRAPH_CHECKER=$dumper cargo test --profile model --test model -- --include-ignored --nocapture 2>&1 | tee "$work/comparison.txt" || return 1
    found=$(grep -c -E "$same_graph" "$work/comparison.txt" || true)
    [ "$found" -eq "$comparisons" ] || {
        echo "the tests passed, but $found of the $comparisons comparisons with the models were made"
        return 1
    }
}
mistakes() { python3 tools/break_on_purpose.py --jobs "$jobs"; }
# Mistakes in the rules of the public functions (euets-fixing), one at a time.
primitive_mistakes() { python3 -B tools/break_primitives.py; }
# The cases the public functions are replayed against (euets-fixing tests/account_cases.rs)
# must be what AccountCases.tla gives. warpspec only: seconds.
account_cases() { python3 -B tools/account_cases.py --check; }
# The same mistakes through the comparison with the model alone. Minutes for each, so only with --deep.
model_mistakes() { python3 tools/break_on_purpose.py --jobs "$jobs" --model-only; }
# Mistakes planted in the models themselves.
# warpspec checks the account settings runs in seconds; --tlc has TLC check them all.
spec_mistakes() {
    if [ "$checker" = tlc ]; then python3 -B tools/break_specs.py --jobs "$jobs" --tlc
    else python3 -B tools/break_specs.py --jobs "$jobs"; fi
}
liveness_mistakes() { python3 -B tools/break_liveness.py --jobs "$jobs"; }

finish() { # the last line, and the exit status
    progress ""
    if [ "$failed" -ne 0 ]; then
        echo "$failed check(s) $FAILED after $(elapsed "$started")s"
        exit 1
    fi
    echo "$1 in $(elapsed "$started")s"
    exit 0
}

if [ "$tier" = fast ]; then
    progress "the generated files and the Rust tests ..."
    step generated generated_files &
    step quick quick_tests &
    wait
    progress ""
    report generated "generated scenario files are up to date"
    report quick "Rust tests, without the comparison with the model"
    finish "fast engine checks passed (no model checker, no deliberate mistakes)"
fi

# ---- the model checker ------------------------------------------------------

scripts/fetch-tools.sh > /dev/null
warpspec="$root/tools/warpspec/node_modules/.bin/warpspec"
if [ "$checker" = warpspec ] && [ ! -x "$warpspec" ]; then
    echo "warpspec is not installed (scripts/fetch-tools.sh needs npm for it). Use --tlc to do without." >&2; exit 2
fi
# Every check may start TLC: the comparison with the models does when it has no graph kept.
[ "$tier" = smoke ] || need_java

# What every run depends on besides its own configuration file.
jar_sum=$(sha256_of "$jar")
warpspec_version=none
[ "$checker" = tlc ] || warpspec_version=$("$warpspec" --version)
tla_sum=$(cd engine/tla && for f in *.tla; do echo "$f"; cat "$f"; done | sha256_of /dev/stdin)

cd engine/tla
counts=state-counts.txt
keys=() whats=() wants=() counts_of=() cache_of=() pids=() weights=()
fresh=0

# Waits until `need` more processors' worth of runs fits within $jobs.
wait_for_room() {
    local need=$1 i busy
    while :; do
        busy=0
        for i in ${pids[@]+"${!pids[@]}"}; do
            if kill -0 "${pids[$i]}" 2> /dev/null; then busy=$((busy + ${weights[$i]}))
            else unset "pids[$i]" "weights[$i]"; fi
        done
        [ "$busy" -gt 0 ] && [ $((busy + need)) -gt "$jobs" ] || return 0
        wait_any
    done
}

# Makes one model checker run, unless the same run has already passed and
# nothing it depends on has changed.
#   key     names the run in state-counts.txt
#   what    the line printed for it
#   config, module
#   want    "holds": no error, and the recorded number of states
#           "holds N": no error, and exactly N states
#           an invariant's name: that invariant is violated
#   only    "tlc" or "warpspec" for runs requiring that checker
#   workers optional, for a TLC run: how many processors it uses. Default:
#           one when several runs go side by side, all of them for a run on its own.
# A TLC run starts in the background, as many at a time as fit in $jobs
# processors. A warpspec run runs here and now, normally on every processor.
# The runs whose specification is a plain MCSpec, with Rest at the horizon.
checks_deadlock() {
    case "$1" in
        AccountSmoke|AccountMC-*|AccountOdd-*|AccountBases|AccountKeys|AccountExpiry|AccountK1Long) return 0 ;;
        *) return 1 ;;
    esac
}
run() {
    local key=$1 what=$2 config=$3 module=$4 want=$5 only=${6:-} workers=${7:-} need sum with threads=auto
    if [ "$only" = warpspec ] && [ "$checker" = tlc ]; then
        echo "skipped under --tlc: $what"
        return 0
    fi
    [ -f "$config" ] || { echo "$config is missing, for the run $key" >&2; exit 2; }
    # A run of a plain MCSpec rests at the horizon (Rest in the MC wrappers), so
    # it is checked for deadlock: a state before the horizon with no step at all
    # is an error. The restricted declarants and the questions keep -deadlock:
    # for them a state with no step can be the answer, not a mistake.
    local tlc_deadlock=-deadlock ws_deadlock=--no-deadlock
    if checks_deadlock "$key"; then tlc_deadlock=; ws_deadlock=; fi
    if [ "$checker" = tlc ] || [ "$only" = tlc ]; then with="$jar_sum tlc2.TLC $tlc_deadlock -config $key.cfg $module"
    else with="$warpspec_version check --cpu --threads $threads $ws_deadlock --quiet $module $key.cfg"; fi
    sum=$({ echo "$with"; cat "$config"; echo "$tla_sum"; } | sha256_of /dev/stdin)
    keys+=("$key"); whats+=("$what"); wants+=("$want"); counts_of+=("$counts"); cache_of+=("$cache_dir/$sum")
    if [ "$cache" = yes ] && [ -f "$cache_dir/$sum" ]; then return 0; fi
    fresh=$((fresh + 1))
    if [ "$checker" = tlc ] || [ "$only" = tlc ]; then
        need_java
        if [ -z "$workers" ]; then
            if [ "$jobs" -gt 1 ]; then workers=1; else workers=auto; fi
        fi
        if [ "$workers" = auto ] || [ "$workers" -gt "$jobs" ]; then need=$jobs; else need=$workers; fi
        wait_for_room "$need"
        progress "model checker run $fresh, TLC, started: $what ..."
        java -XX:+UseParallelGC -cp "$jar" tlc2.TLC $tlc_deadlock -workers "$workers" \
            -metadir "$work/meta/$key" -config "$config" "$module" > "$work/out/$key.txt" 2>&1 &
        pids+=($!); weights+=("$need")
    else
        progress "model checker run $fresh, warpspec: $what ..."
        local seconds=${WARPSPEC_TIMEOUT:-600} status=0  # per run; slower machines set more
        with_timeout "$seconds" "$warpspec" check --cpu --threads "$threads" $ws_deadlock --quiet "$module" "$config" > "$work/out/$key.txt" 2>&1 || status=$?
        # GNU timeout returns 124. The perl fallback uses SIGALRM (128+14).
        if [ "$status" = 124 ] || [ "$status" = 142 ]; then
            echo "warpspec timed out after ${seconds}s checking $key" > "$work/out/$key.txt"
        fi
    fi
}

# Judges every run, in the order they were named. What a run found is one
# line: its number of distinct states, or "violated <Invariant>". A cached
# run is judged from that line exactly as a fresh one.
judge() {
    local i key want out found last expected how
    progress ""
    : > "$work/recorded-state-counts.txt"; : > "$work/recorded-smoke-counts.txt"
    : > "$work/recorded-deep-counts.txt"
    for i in "${!keys[@]}"; do
        key=${keys[$i]} want=${wants[$i]} out="$work/out/${keys[$i]}.txt"
        if [ -f "$out" ]; then
            how=""
            if grep -q '^warpspec timed out' "$out"; then
                fail_run "$i" "model checker timed out"
                continue
            fi
            if grep -q "No error has been found" "$out"; then
                # The last count the model checker prints: "N states generated, M distinct states found, 0 states left on queue."
                last=$(grep -E '^[0-9]+ states generated, [0-9]+ distinct states found, 0 states left on queue' "$out" | tail -1 || true)
                found=$(sed -E 's/^[0-9]+ states generated, ([0-9]+) distinct.*/\1/' <<< "$last")
            else
                found=$(sed -n -E -e 's/.*Invariant ([A-Za-z0-9_]+) is violated.*/violated \1/p' \
                    -e 's/.*Temporal property ([A-Za-z0-9_]+) was violated.*/violated \1/p' \
                    -e 's/.*Action property ([A-Za-z0-9_]+) is violated.*/violated \1/p' "$out" | head -1)
            fi
        else
            how=", cached"
            found=$(cat "${cache_of[$i]}")
        fi
        if [ "${want%% *}" != holds ]; then
            if [ "$found" = "violated $want" ]; then echo "$OK: ${whats[$i]}${how:+ (cached)}"
            else fail_run "$i" "property $want was not violated"; continue; fi
        else
            case "$found" in
                violated*) fail_run "$i" "the model checker did not finish without error"; continue ;;
                "") if [ -f "$out" ] && grep -q "No error has been found" "$out"; then fail_run "$i" "no final count of states in the output"
                    else fail_run "$i" "the model checker did not finish without error"; fi
                    continue ;;
            esac
            if [ "$want" = holds ]; then
                printf '%s\t%s\n' "$key" "$found" >> "$work/recorded-${counts_of[$i]}"
                if [ "$record" = yes ]; then echo "$OK: ${whats[$i]} ($found states, recorded)"; continue; fi
                expected=$(awk -F'\t' -v k="$key" '$1 == k { print $2 }' "${counts_of[$i]}" 2> /dev/null || true)
                [ -n "$expected" ] || { fail_run "$i" "no count for $key in ${counts_of[$i]}. Run with --record-states."; continue; }
            else
                expected=${want#holds }
            fi
            if [ "$found" = "$expected" ]; then echo "$OK: ${whats[$i]} ($found states$how)"
            else fail_run "$i" "$found states, expected $expected"; continue; fi
        fi
        # Only a run that passed is kept, so a failure is always run again. It
        # takes its place whole, for another check may be reading at this moment.
        if [ "$cache" = yes ] && [ -f "$out" ]; then
            echo "$found" > "${cache_of[$i]}.$$" && mv "${cache_of[$i]}.$$" "${cache_of[$i]}"
        fi
    done
}
fail_run() { # index, reason
    echo "$FAILED: ${whats[$1]}: $2"
    if [ -f "$work/out/${keys[$1]}.txt" ]; then
        tail -20 "$work/out/${keys[$1]}.txt"
        java_hint "$work/out/${keys[$1]}.txt"
    else echo "(from the cache: ${cache_of[$1]}. --no-cache runs it again.)"; fi
    failed=$((failed + 1))
}

# The smoke run: the account at bounds that finish in seconds.
smoke_runs() {
    counts=smoke-counts.txt
    run Prepared "prepared totals equal dated replay" Prepared.cfg Prepared.tla "holds 18279" tlc
    run PreparedLate "forecast surviving import day violates replay" PreparedLate.cfg Prepared.tla Replay tlc
    run Versions "keyed books match dated replay" Versions.cfg Versions.tla holds tlc
    run VersionsPooled "cross-account replacements violate isolation" VersionsPooled.cfg Versions.tla Isolation tlc
    run VersionsEarly "early purchases violate the opening" VersionsEarly.cfg Versions.tla Opening tlc
    run VersionsOver "reporting more than bought violates the cap" VersionsOver.cfg Versions.tla Headroom tlc
    run VersionsStale "ignoring withdrawals violates isolation" VersionsStale.cfg Versions.tla Isolation tlc
    run AccountSmoke "smoke: account" AccountSmoke.cfg AccountMC.tla holds
    counts=state-counts.txt
}

if [ "$tier" = smoke ]; then
    step quick quick_tests &
    { [ "$checker" = tlc ] || step_cached account_cases account_cases; } &
    smoke_runs
    progress "waiting for the Rust tests and any TLC run ..."
    wait
    judge
    report quick "Rust tests, without the comparison with the model"
    [ "$checker" = tlc ] || report account_cases "the functions' cases are what the account model gives" '^ok: [0-9]+ account cases.*'
    finish "smoke checks passed ($fresh model checker run(s), $((${#keys[@]} - fresh)) cached)"
fi

# Everything that is not a model checker run goes on alongside them, at once. The fixing
# check starts first: its model checker runs are the longest, and are kept by their models
# alone. The planted model and progress mistakes and the account cases read no Rust, so a
# change to the Rust does not run them again. The steps that build the Rust wait for the
# Rust tests, which build it once for them all, then go side by side.
step fixing "$root/scripts/check-fixing.sh" &
step generated generated_files &
{ [ "$checker" = tlc ] || step_cached account_cases account_cases; } &
step_cached spec_mistakes spec_mistakes &
{ [ "$checker" = tlc ] || step_cached liveness_mistakes liveness_mistakes; } &
(
    step quick quick_tests || exit 0
    step_cached comparison comparison &
    step_cached mistakes mistakes &
    step_cached primitive_mistakes primitive_mistakes &
    wait
    [ "$deep" != yes ] || step_cached model_mistakes model_mistakes
) &

smoke_runs

# One state for each scenario's start and one for each step.
run AccountScenarios "scenarios: no step differs, all 274 steps reached" AccountScenarios.cfg AccountScenarios.tla "holds 289" tlc

# X3 is the legacy flag the rules ignore: each pair of runs that differ only in
# X3 must have the same recorded number of states, or a rule has started to read it.
for f in AccountMC AccountK1; do for t in TT TF FT FF; do
    a=$(awk -v k="$f-${t}T" '$1 == k { print $2 }' state-counts.txt)
    b=$(awk -v k="$f-${t}F" '$1 == k { print $2 }' state-counts.txt)
    [ "$a" = "$b" ] || { echo "state-counts.txt: $f-${t}T has $a states and $f-${t}F has $b, but X3 should change nothing" >&2; exit 1; }
done; done

# X4 (rounding) cannot change anything with the even emissions of AccountMC.cfg
# and AccountK1.cfg, so X1 to X3 vary there and X4 varies in the odd-emission runs.
for x1 in TRUE FALSE; do for x2 in TRUE FALSE; do for x3 in TRUE FALSE; do
    tag="${x1:0:1}${x2:0:1}${x3:0:1}"
    s="X1=$x1 X2=$x2 X3=$x3"
    for f in AccountMC AccountK1; do
        sed -e "s/CarryOverCounts = .*/CarryOverCounts = $x1/" \
            -e "s/HoldingBeforeSurrender = .*/HoldingBeforeSurrender = $x2/" \
            -e "s/RepurchaseBeforeSurrender = .*/RepurchaseBeforeSurrender = $x3/" "$f.cfg" > "$work/cfg/$f-$tag.cfg"
    done
    run "AccountMC-$tag" "P1 to P11, $s" "$work/cfg/AccountMC-$tag.cfg" AccountMC.tla holds
    run "AccountK1-$tag" "K1 minimal declarant loses nothing, $s" "$work/cfg/AccountK1-$tag.cfg" AccountMC.tla holds
done; done; done
for x4 in TRUE FALSE; do
    tag="${x4:0:1}"
    for f in AccountOdd AccountK1Odd; do
        sed -e "s/RequiredRoundsUp = .*/RequiredRoundsUp = $x4/" "$f.cfg" > "$work/cfg/$f-$tag.cfg"
    done
    run "AccountOdd-$tag" "P1 to P11 with an odd emission, X4=$x4" "$work/cfg/AccountOdd-$tag.cfg" AccountMC.tla holds
    run "AccountK1Odd-$tag" "K1 with odd emissions, X4=$x4" "$work/cfg/AccountK1Odd-$tag.cfg" AccountMC.tla holds
done
# The two account graphs that widen the comparison with the Rust code: imports
# with separate holding and assessment bases, and a vintage held as two lots.
run AccountBases "P1 to P12 with separate holding and assessment bases" AccountBases.cfg AccountMC.tla holds
run AccountKeys "P1 to P12 with two price keys" AccountKeys.cfg AccountMC.tla holds
run AccountExpiry "P1 to P12 over four years: an ordinary lot expires" AccountExpiry.cfg AccountMC.tla holds

run AccountK1Long "K1 through ordinary expiry in November 2029" AccountK1Long.cfg AccountMC.tla holds
run AccountK1Finishes "K1 is not empty: a minimal declarant can finish" AccountK1Finishes.cfg AccountMC.tla NeverFinishes
run AccountK2 "K2 a compliant declarant can lose certificates" AccountK2.cfg AccountMC.tla NothingCancelled
run AccountK3 "K3 cancelled, then needed again" AccountK3.cfg AccountMC.tla NoCancelThenRebuy

# Progress under the fairness each module states (engine/tla/COVERAGE.md).
run AccountLive "A1 to A3 time turns, liable years close, lots leave" AccountLive.cfg AccountLive.tla holds
run AccountMinimalLive "A1, A4 the minimal declarant is never stuck" AccountMinimalLive.cfg AccountLive.tla holds
run AccountMinimalStuck "K1's purchase bound can strand a minimal declarant" AccountMinimalStuck.cfg AccountLive.tla A1_TimeTurns warpspec

if [ "$deep" = yes ]; then
    counts=deep-counts.txt
    run AccountDeep "deep: P1 to P12 over four years" AccountDeep.cfg AccountMC.tla holds
    run AccountLiveLong "deep: A1 to A3 through November 2029" AccountLiveLong.cfg AccountLive.tla holds
    counts=state-counts.txt
fi
progress "waiting for TLC and the Rust checks ..."
wait

judge
if [ "$record" = yes ] && [ "$failed" -eq 0 ]; then
    for counts in state-counts.txt smoke-counts.txt deep-counts.txt; do
        if [ "$counts" = deep-counts.txt ] && [ "$deep" != yes ]; then continue; fi
        { echo "# Distinct states of each model checker run that must find no error."
          echo "# Written by scripts/check-engine.sh --record-states. A change here means a model or its bounds changed."
          cat "$work/recorded-$counts"; } > "$counts"
        echo "$OK: wrote engine/tla/$counts"
    done
fi

cd "$root"
report generated "generated scenario files are up to date"
report quick "Rust tests, without the comparison with the model"
report comparison "the same states and transitions as the model, $comparisons graphs" "$same_graph"
report mistakes "every deliberate mistake fails the tests" '^all [0-9]+ mistakes caught'
[ "$checker" = tlc ] || report account_cases "the functions' cases are what the account model gives" '^ok: [0-9]+ account cases.*'
report primitive_mistakes "every mistake in a public function's rules fails the tests" '^all [0-9]+ mistakes in the primitives caught.*'
report spec_mistakes "every mistake planted in the model is caught" '^all [0-9]+ mistakes in the models caught'
[ "$deep" != yes ] || report model_mistakes "the comparison alone catches every mistake in the machine" '^all [0-9]+ mistakes caught by the comparison alone'
[ "$checker" = tlc ] || report liveness_mistakes "every progress mistake is caught" '^all [0-9]+ progress mistakes caught.*'
report fixing "CBAM fixing against TLC" '.*TLC markets matched.*|TLC:.*|fixing checks passed:.*'
finish "engine checks passed ($fresh model checker run(s), $((${#keys[@]} - fresh)) cached)"
