"""Check the actual platform wheel in a clean temporary environment with no downloads."""

import os
import subprocess
import sys
import tempfile
import venv
from pathlib import Path


def main() -> None:
    if len(sys.argv) != 2 or not sys.argv[1].endswith(".whl"):
        raise SystemExit("Usage: python scripts/check-wheel.py path/to/quant_cbam-*.whl")
    wheel = Path(sys.argv[1]).resolve(strict=True)
    if not wheel.name.startswith("quant_cbam-") or "-py3-none-" not in wheel.name or wheel.name.endswith("-any.whl"):
        raise SystemExit("Expected a platform-specific py3-none wheel for quant_cbam")
    tests = Path(__file__).resolve().parents[1] / "python" / "tests"
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        venv.create(root / "env", with_pip=True)
        py = root / "env" / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
        subprocess.run(
            [py, "-I", "-m", "pip", "--isolated", "install", "--no-index", "--no-deps", wheel],
            cwd=root,
            check=True,
        )
        subprocess.run(
            [py, "-I", "-m", "unittest", "discover", "-s", tests],
            cwd=root,
            check=True,
        )


if __name__ == "__main__":
    main()
