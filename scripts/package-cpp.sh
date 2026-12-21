#!/usr/bin/env bash
# Build the prebuilt C++ package: headers, libeuets_c (static and shared) and a CMake package
# file, so a program needs only find_package(quant_cbam), not Rust.
#
#   scripts/package-cpp.sh             # build, check and archive into dist/
#   scripts/package-cpp.sh --no-check  # skip building the sample program against it
#
# Needs cmake (3.21 or later), a C and C++ compiler, and cargo.
#
# Steps, stopping at the first failure:
#   1. Configure cpp/ in Release, build the Rust library, install into a staging prefix.
#   2. Archive the prefix as dist/quant_cbam-VERSION-OS-ARCH.tar.gz (.zip on Windows).
#   3. Unpack elsewhere, then build and run the consumer and interface tests against
#      the extracted package only, linked statically and then shared.
# Prints the archive's path last. Exit status: 0 when every step passed.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh

check=1
case "${1:-}" in
    "") ;;
    --no-check) check=0 ;;
    -h | --help) print_help "$0"; exit 0 ;;
    *) bad_usage "$0" "unknown argument '$1'" ;;
esac
command -v cmake > /dev/null 2>&1 || { echo "cmake not found: install CMake 3.21 or later." >&2; exit 2; }

version=$(sed -n 's/^version = "\([0-9.]*\)"$/\1/p' engine/Cargo.toml | head -n 1)
case "$(uname -s)" in
    Darwin) os=macos ;;
    Linux) os=linux ;;
    MINGW* | MSYS* | CYGWIN* | Windows_NT) os=windows ;;
    *) os=$(uname -s | tr '[:upper:]' '[:lower:]') ;;
esac
case "$(uname -m)" in
    arm64 | aarch64) arch=arm64 ;;
    x86_64 | amd64 | AMD64) arch=x86_64 ;;
    *) arch=$(uname -m) ;;
esac
name="quant_cbam-$version-$os-$arch"
work="build/package"
prefix="$work/$name"
rm -rf "$work"
mkdir -p "$work" dist

printf '\n== build and install %s\n' "$name"
cmake -S cpp -B "$work/build" -DCMAKE_BUILD_TYPE=Release -DQUANT_CBAM_TESTS=OFF -DQUANT_CBAM_INSTALL=ON
cmake --build "$work/build" --config Release
cmake --install "$work/build" --config Release --prefix "$prefix"

printf '\n== archive\n'
if [ "$os" = windows ]; then archive="dist/$name.zip"; flags=(cf); format=--format=zip
else archive="dist/$name.tar.gz"; flags=(cfz); format=--format=gnutar; fi
rm -f "$archive"
(cd "$work" && cmake -E tar "${flags[@]}" "../../$archive" "$format" "$name")

if [ "$check" = 1 ]; then
    # Test the files a recipient gets, including the relative paths in the
    # CMake package. Remove the staging copy so stale paths cannot work.
    archive_path="$PWD/$archive"
    rm -rf "$prefix"
    mkdir -p "$work/unpacked"
    (cd "$work/unpacked" && cmake -E tar xf "$archive_path")
    abs_prefix=$(cd "$work/unpacked/$name" && pwd)
    for shared in OFF ON; do
        printf '\n== sample program against the package, QUANT_CBAM_SHARED=%s\n' "$shared"
        dir="$work/consumer-$shared"
        cmake -S cpp/tests/consumer -B "$dir" -DCMAKE_BUILD_TYPE=Release \
            -DCMAKE_PREFIX_PATH="$abs_prefix" -DQUANT_CBAM_SHARED="$shared"
        cmake --build "$dir" --config Release
        ctest --test-dir "$dir" -C Release --output-on-failure
    done
fi
echo "$archive"
