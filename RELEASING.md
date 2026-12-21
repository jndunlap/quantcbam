# Release checklist

Run commands from the repository root unless a step specifies `engine/`.
Follow the [release policy](CONTRIBUTING.md#changelog-and-releases) for versions and tags.
Preparation builds local artifacts. It never uploads them.

## Prepare a candidate

- [ ] Record the candidate commit and check the changelog, release versions,
  internal crate dependency versions, minimum Rust version and ABI requirement.
  Include the Python migration notes in [python/README.md](python/README.md).
- [ ] On a clean checkout, run `scripts/fetch-tools.sh`, `scripts/check-engine.sh`,
  `scripts/check-python.sh` and `scripts/check-cpp.sh`. Follow the
  [documentation checks](docs/README.md#checks). Inspect skips and failures.
- [ ] In `engine/` run `cargo fmt --all --check`,
  `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked`.
  Run `cargo +nightly miri test --locked -p euets-c --test abi --test unwinding`.
- [ ] In `engine/` choose a fresh directory with `pkgdir=$(mktemp -d)`. Run
  `CARGO_TARGET_DIR="$pkgdir" cargo +nightly package --workspace --locked` to
  verify all four crates together. A fresh path keeps Cargo from reusing an
  earlier candidate with the same version. Inspect each archive in
  `"$pkgdir/package"` for its README, sources and build inputs. Check
  the bundled CSV tables in `euets-rules` and the example in `cbam-engine`.
- [ ] Build one source archive with `uv build --sdist --out-dir dist python`.
  Check that it contains the Cargo workspace, lockfile, data and both licenses,
  with no local shared library or build directory. Unset `EUETS_ENGINE_DIR`,
  `EUETS_NO_CARGO` and `QUANT_CBAM_LIBRARY`. Install just that archive in an
  empty environment with Cargo available and run the smoke test below.
- [ ] From that same archive, on Linux x86-64, macOS arm64 and Windows x64,
  run `uvx --python 3.12 cibuildwheel@4.4.0 --output-dir wheelhouse dist/*.tar.gz`
  in Bash. Use a native runner for each target. The Linux builder needs Docker.
  Inspect the `py3-none-<platform>` tags and confirm each wheel contains the
  native library for only its target. Install each wheel under Python 3.9 and
  3.12 outside the checkout without Cargo. Run this test in each environment.

```python
from decimal import Decimal
import quant_cbam as qc

rows = [qc.Auction("2027-04-06", "83.05", 1000)]
assert qc.price(rows, "2027-04-14") == Decimal("83.05")
assert qc.surrender([], 2027).certificates == 0
```

- [ ] Collect the wheels and source archive in a clean staging directory.
  Check their metadata with `uvx twine check --strict` on the staged files.
  Record the artifact filenames, hashes and test results with the candidate.

## Publish only after explicit approval

- [ ] Confirm registry ownership, destination, release version and exact artifacts
  with the release owner. Obtain credentials at release time. Keep them out of
  source control, shell history, workflow files and build logs.
- [ ] Release `euets-fixing` and `euets-rules` first, followed by `cbam-engine`
  and finally `euets-c`. Wait for each dependency to resolve in the registry
  before running the next crate's `cargo publish --dry-run` and approved upload.
- [ ] Upload only the reviewed source archive and platform wheels to PyPI.
  Confirm downloads match the recorded hashes, repeat the install checks from
  the registries and attach the results to the release notes.
