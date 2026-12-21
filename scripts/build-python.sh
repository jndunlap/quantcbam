#!/usr/bin/env bash
# Builds the C library (crate euets-c) and puts it in the Python package.
#
#   scripts/build-python.sh
#
# Needs cargo. Afterwards `PYTHONPATH=python python3 -c "import quant_cbam"` works
# from the repository, and `pip install ./python` installs the package with
# the library inside it. Run it again after any change under engine/crates.
set -euo pipefail
cd "$(dirname "$0")/.."

command -v cargo > /dev/null 2>&1 || { echo "cargo not found. The library is built with cargo." >&2; exit 2; }

(cd engine && cargo build --release --locked -p euets-c)

case "$(uname -s)" in
    Darwin) name=libeuets_c.dylib ;;
    MINGW* | MSYS* | CYGWIN*) name=euets_c.dll ;;
    *) name=libeuets_c.so ;;
esac
built="${CARGO_TARGET_DIR:-engine/target}/release/$name"
[ -f "$built" ] || { echo "$built was not built" >&2; exit 1; }
# Copy to a new file and rename it, so a running Python keeps the library it loaded.
cp "$built" "python/quant_cbam/$name.new"
mv "python/quant_cbam/$name.new" "python/quant_cbam/$name"
echo "python/quant_cbam/$name"
