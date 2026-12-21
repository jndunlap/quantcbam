#!/usr/bin/env bash
# The one check for the C++ interface (cpp/).
#
#   scripts/check-cpp.sh            # everything below. Seconds once the library is built
#   scripts/check-cpp.sh --quick    # the C++17 tests only
#   scripts/check-cpp.sh --bench    # build optimised and print how long each call takes
#
# Needs a C and a C++ compiler ($CC and $CXX, else cc and c++), and cargo when the library is
# missing or older than the Rust under engine/crates.
#
# Steps, stopping at the first failure:
#   1. Build engine/target/release/libeuets_c if anything under engine/crates is newer.
#   2. The C header alone, as C89, C99 and C11, warnings as errors, and its test program.
#   3. The C++ tests in C++17 and C++20, warnings as errors, linked statically.
#   4. The tests under AddressSanitizer and UndefinedBehaviorSanitizer, then ThreadSanitizer.
#   5. The tests linked against the shared library.
# Exit status: 0 when every step passed.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh

mode=full
case "${1:-}" in
    "") ;;
    --quick) mode=quick ;;
    --bench) mode=bench ;;
    -h | --help) print_help "$0"; exit 0 ;;
    *) bad_usage "$0" "unknown argument '$1'" ;;
esac

CC=${CC:-cc}
CXX=${CXX:-c++}
for tool in "$CC" "$CXX"; do
    command -v "$tool" > /dev/null 2>&1 || { echo "$tool not found: set CC and CXX to a C and a C++ compiler." >&2; exit 2; }
done

step() { printf '\n== %s\n' "$*"; }
out=$(mktemp -d "${TMPDIR:-/tmp}/check-cpp.XXXXXX")
trap 'rm -rf "$out"' EXIT

release=engine/target/release
static=$release/libeuets_c.a
case "$(uname -s)" in
    Darwin) shared_name=libeuets_c.dylib; sys_libs="" ;;
    MINGW* | MSYS* | CYGWIN*) shared_name=euets_c.dll; sys_libs="-lws2_32 -luserenv -lbcrypt -lntdll -ladvapi32" ;;
    *) shared_name=libeuets_c.so; sys_libs="-lpthread -ldl -lm" ;;
esac

step "engine library"
if [ ! -f "$static" ] || [ -n "$(find engine/crates engine/Cargo.lock -newer "$static" -type f -print -quit)" ]; then
    command -v cargo > /dev/null 2>&1 || { echo "cargo not found, and $static is missing or older than engine/crates." >&2; exit 2; }
    (cd engine && cargo build --release --locked -p euets-c)
else
    echo "$static is up to date"
fi

warn=(-Wall -Wextra -Wpedantic -Werror -Wconversion -Wshadow -Icpp/include)
tests=cpp/tests/test_quant_cbam.cpp

# cxx NAME FLAGS...: builds the tests with FLAGS, linked statically, and runs them.
cxx() {
    local name=$1
    shift
    # shellcheck disable=SC2086 # sys_libs is a list of flags
    "$CXX" "$@" "${warn[@]}" "$tests" "$static" $sys_libs -o "$out/$name"
    "$out/$name"
}

if [ "$mode" = bench ]; then
    step "benchmark (optimised, C++20)"
    # shellcheck disable=SC2086
    "$CXX" -std=c++20 -O2 -DNDEBUG -Icpp/include cpp/bench/bench.cpp "$static" $sys_libs -o "$out/bench"
    "$out/bench"
    exit 0
fi

step "C++17 tests"
cxx t17 -std=c++17
[ "$mode" = quick ] && exit 0

step "C header as C89, C99 and C11"
for std in c89 c99 c11; do
    # shellcheck disable=SC2086
    "$CC" -std=$std -Wall -Wextra -Wpedantic -Werror -Icpp/include cpp/tests/c_header.c "$static" $sys_libs -o "$out/c_$std"
    "$out/c_$std"
done

step "C++20 tests"
cxx t20 -std=c++20

step "AddressSanitizer and UndefinedBehaviorSanitizer"
cxx asan -std=c++17 -g -fsanitize=address,undefined -fno-sanitize-recover=all

step "ThreadSanitizer"
if "$CXX" -fsanitize=thread -x c++ - -o "$out/probe" <<< 'int main() {}' > /dev/null 2>&1; then
    cxx tsan -std=c++17 -g -fsanitize=thread
else
    echo "skipped: $CXX has no ThreadSanitizer here"
fi

step "shared library"
if [ -f "$release/$shared_name" ]; then
    "$CXX" -std=c++17 "${warn[@]}" "$tests" -L"$release" -leuets_c -Wl,-rpath,"$PWD/$release" -o "$out/shared"
    "$out/shared"
else
    echo "skipped: $release/$shared_name is missing"
fi

printf '\nAll C++ checks passed.\n'
