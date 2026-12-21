# Helpers shared by the scripts. Source it: `. scripts/lib.sh`.
# Works in Bash 3.2 (macOS) and later, on macOS and Linux, with no tools
# beyond what both systems ship and the python3 the checks need anyway.

# print_help FILE: prints the comment at the head of a script, which is its help.
print_help() {
    awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$1"
}

# bad_usage SCRIPT MESSAGE...: says what was wrong with the arguments, and stops.
bad_usage() {
    local script=$1
    shift
    echo "$script: $*" >&2
    echo "Try: $script --help" >&2
    exit 2
}

# Prints the number of processors.
ncpu() {
    getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 1
}

# jobs_wanted: prints $JOBS, or the number of processors. Stops if JOBS is not a count.
jobs_wanted() {
    local n=${JOBS:-$(ncpu)}
    case "$n" in
        ''|*[!0-9]*|0) echo "JOBS must be a whole number, 1 or more. It is '$n'." >&2; return 2 ;;
    esac
    echo "$n"
}

# sha256_of FILE: prints the lowercase hex digest only.
sha256_of() {
    if command -v sha256sum > /dev/null 2>&1; then sha256sum < "$1" | cut -d' ' -f1
    elif command -v shasum > /dev/null 2>&1; then shasum -a 256 < "$1" | cut -d' ' -f1
    else openssl dgst -sha256 < "$1" | sed 's/^.*= *//'
    fi
}

# sha256_check FILE HEX: returns non-zero on mismatch, and says so.
sha256_check() {
    local found
    found=$(sha256_of "$1")
    if [ "$found" != "$2" ]; then
        echo "checksum mismatch for $1: expected $2, found $found" >&2
        return 1
    fi
}

# sha256_tree PATH...: prints one digest for every file at or under the paths:
# its name as given here, and its contents. So it changes when a file is
# edited, added, removed or renamed. Cargo's own target directories are left
# out. Fails, printing nothing, if a path is missing or a file cannot be read.
sha256_tree() {
    local path files sums
    for path in "$@"; do
        [ -e "$path" ] || { echo "sha256_tree: $path is missing" >&2; return 1; }
    done
    files=$(find "$@" -type d -name target -exec test -e '{}/CACHEDIR.TAG' ';' -prune \
        -o '(' -type f -o -type l ')' -print | LC_ALL=C sort) || return 1
    [ -n "$files" ] || { echo "sha256_tree: no files under $*" >&2; return 1; }
    sums=$(printf '%s\n' "$files" | tr '\n' '\0' | {
        if command -v sha256sum > /dev/null 2>&1; then xargs -0 sha256sum
        elif command -v shasum > /dev/null 2>&1; then xargs -0 shasum -a 256
        else xargs -0 openssl dgst -sha256
        fi
    }) || return 1
    # One line for each file, or a file went unread.
    [ "$(printf '%s\n' "$sums" | wc -l)" -eq "$(printf '%s\n' "$files" | wc -l)" ] || return 1
    printf '%s\n' "$sums" | sha256_of /dev/stdin
}

# java_major: prints the major version of the java on the PATH (8, 11, 21, ...),
# or nothing when there is none. On macOS /usr/bin/java is a placeholder that
# fails until a JDK is installed.
java_major() {
    java -version 2>&1 | sed -n '1s/.*version "\(1\.\)\{0,1\}\([0-9][0-9]*\).*/\2/p' || true
}

# Waits for any one background job of this shell to end. Returns at once if
# none is running. Bash before 4.3 has no `wait -n`: there it looks ten times
# a second, sleeping in between.
wait_any() {
    local running
    running=$(jobs -rp | wc -l)
    [ "$running" -gt 0 ] || return 0
    if [ "${BASH_VERSINFO[0]}" -gt 4 ] || { [ "${BASH_VERSINFO[0]}" -eq 4 ] && [ "${BASH_VERSINFO[1]}" -ge 3 ]; }; then
        wait -n 2> /dev/null || true
        return 0
    fi
    while [ "$(jobs -rp | wc -l)" -ge "$running" ]; do sleep 0.1; done
}

# temp_dir: makes a directory for temporary files and prints its name. Under
# $TMPDIR when that is set (which a bare `mktemp -d` on macOS ignores), so a
# script started by another keeps its files inside the other's directory.
temp_dir() {
    local base=${TMPDIR:-/tmp}
    mktemp -d "${base%/}/cbam.XXXXXX"
}

# stop_jobs: stops the background jobs of this shell that are still running,
# and everything they started, and waits until they are gone. For a trap, so
# that nothing is left running, or writing to a directory about to be removed,
# after the script is interrupted. Does nothing when no job is running.
stop_jobs() {
    local roots all pid tries=0
    roots=$(jobs -rp | tr '\n' ' ')
    [ -n "${roots// /}" ] || return 0
    # Every process below the jobs: ps gives each process and its parent.
    all=$(ps -A -o pid= -o ppid= 2> /dev/null | awk -v roots="$roots" '
        BEGIN { n = split(roots, r, " "); for (i = 1; i <= n; i++) want[r[i]] = 1 }
        { pid[NR] = $1; parent[NR] = $2 }
        END {
            do {
                more = 0
                for (i = 1; i <= NR; i++) if ((parent[i] in want) && !(pid[i] in want)) { want[pid[i]] = 1; more = 1 }
            } while (more)
            for (p in want) print p
        }') || all=$roots
    # shellcheck disable=SC2086  # a list of process numbers
    kill ${all:-$roots} 2> /dev/null || true
    wait 2> /dev/null || true
    # The jobs' own children are not this shell's to wait for: look, for up to two seconds.
    while [ "$tries" -lt 20 ]; do
        for pid in $all; do
            if kill -0 "$pid" 2> /dev/null; then tries=$((tries + 1)); sleep 0.1; continue 2; fi
        done
        break
    done
}

# Prints the time in seconds, with a fraction, for timing a step.
now() {
    python3 -c 'import time; print("%.2f" % time.time())'
}

# elapsed START: prints the seconds since START (from `now`), one decimal.
elapsed() {
    python3 -c 'import sys, time; print("%.1f" % (time.time() - float(sys.argv[1])))' "$1"
}

# with_timeout SECONDS COMMAND...: runs the command, and stops it after that long.
with_timeout() {
    local seconds=$1
    shift
    if command -v timeout > /dev/null 2>&1; then timeout "$seconds" "$@"
    elif command -v gtimeout > /dev/null 2>&1; then gtimeout "$seconds" "$@"
    else perl -e 'alarm shift; exec @ARGV or die "$ARGV[0]: $!\n"' "$seconds" "$@"
    fi
}

# Colour for the words that say how a check came out, when the output is a
# terminal and NO_COLOR is not set. Otherwise the words are plain.
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != dumb ]; then
    OK=$'\033[32mok\033[0m' FAILED=$'\033[1;31mFAILED\033[0m'
else
    OK=ok FAILED=FAILED
fi
