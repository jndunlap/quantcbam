#!/usr/bin/env bash
# Installs quant_cbam from this checkout into a new, empty virtual environment and
# checks that it works there: the one-command install a user runs.
#
#   scripts/check-install.sh            # with uv if it is installed, else python3 -m venv and pip
#   scripts/check-install.sh --pip      # with pip, even if uv is installed
#
# Needs cargo (the install builds the engine) and python3 3.9 or later.
# Checks: the install builds the engine; the package imports outside the
# repository; the functions answer; the wheel is tagged
# py3-none-<this platform>. Leaves nothing behind but a temporary directory,
# which it removes.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh

use=uv
case "${1:-}" in
    --pip) use=pip ;;
    -h | --help) print_help "$0"; exit 0 ;;
    "") command -v uv > /dev/null 2>&1 || use=pip ;;
    *) bad_usage "$0" "unknown argument $1" ;;
esac

command -v cargo > /dev/null 2>&1 || { echo "cargo not found: the install builds the engine with it." >&2; exit 2; }
repo=$(pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo "== install with $use into a new environment"
if [ "$use" = uv ]; then
    uv venv -q "$work/venv"
    VIRTUAL_ENV="$work/venv" uv pip install -q "$repo/python"
    (cd "$work" && uv build -q --wheel -o "$work/dist" "$repo/python")
else
    python3 -m venv "$work/venv"
    "$work/venv/bin/python" -m pip install -q --disable-pip-version-check "$repo/python"
    "$work/venv/bin/python" -m pip wheel -q --disable-pip-version-check --no-deps -w "$work/dist" "$repo/python"
fi

echo "== use it from outside the repository"
(cd "$work" && "$work/venv/bin/python" -I - << 'PY'
import os
import sys
from importlib.metadata import version

def offline(event, args):
    if event.startswith("socket."):
        raise AssertionError(f"unexpected network use during import or calculation: {event}")

sys.addaudithook(offline)
import quant_cbam as qc

assert version("quant_cbam")
assert "site-packages" in qc.__file__, qc.__file__
auctions = [qc.Auction(f"2027-01-{d:02d}", "80.00", 1000) for d in (11, 12, 13, 14)]
price = qc.price_in_force(auctions, "2027-01-19")
assert str(price.value) == "80.00", price
assert qc.required_holding([qc.Import("2027-01-15", 80_000, 4_000)], "2027-04-07") == 2_000
assert qc.last_week_of_quarter("2027-06-30")
imports = [qc.Import("2027-02-01", 60_000, 10)]
assert qc.surrender_due(imports, 2027).certificates == 10
assert qc.repurchase_cap(imports, 2027, bought=18, as_of="2028-10-01") == 5
lot = qc.holding_split(imports, 2027, quantity=18, bought="2027-03-01")
assert (lot.surrendered, lot.refundable, lot.at_risk) == (10, 5, 3)
assert qc.price(auctions, "2027-01-19") == price.value
assert qc.holding(imports, ["2027-03-31", "2027-06-30"]) == [0, 5]
assert qc.holding(imports, "2027-06-30", explain=True)["rule_url"].endswith("#art_22")
assert qc.last_week("2027-06-30")
assert qc.surrender(imports, 2027).quantity == 10
assert qc.repurchase(imports, 2027, purchased=18, as_of="2028-10-01") == 5
assert qc.serialize(qc.split(imports, 2027, quantity=18, purchased_on="2027-03-01"))["at_risk"] == 3
assert "as_of" in qc.schema("holding")["required"]
print(f"quant_cbam from {os.path.dirname(qc.__file__)}")
print(f"  {price}")
PY
)

echo "== the wheel"
wheel=$(ls "$work/dist"/quant_cbam-*.whl)
echo "  $(basename "$wheel")"
case "$(basename "$wheel")" in
    *-py3-none-*) ;;
    *) echo "the wheel should be tagged py3-none-<platform>" >&2; exit 1 ;;
esac
case "$(basename "$wheel")" in
    *-any.whl) echo "the wheel holds a compiled library, so it must not be tagged any" >&2; exit 1 ;;
esac
case "$(basename "$wheel")" in
    *-macosx_*)
        unzip -p "$wheel" quant_cbam/libeuets_c.dylib > "$work/engine.dylib"
        case "$wheel" in
            *_arm64.whl) lipo "$work/engine.dylib" -verify_arch arm64 ;;
            *_x86_64.whl) lipo "$work/engine.dylib" -verify_arch x86_64 ;;
            *_universal2.whl) lipo "$work/engine.dylib" -verify_arch arm64 x86_64 ;;
            *) echo "unexpected macOS wheel architecture" >&2; exit 1 ;;
        esac
        ;;
esac
echo "install check passed"
