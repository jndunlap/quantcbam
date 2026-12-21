"""Builds the Rust engine while the package is installed, so one command installs quant_cbam.

    uv pip install ./python          # or: pip install ./python

It builds the bundled engine from a source archive or ../engine from a
checkout and puts the shared library inside the package, as
scripts/build-python.sh does. Needs cargo (Rust 1.82 or later); the engine has
no outside crates, so the build reads nothing from the network.

Environment:
  EUETS_ENGINE_DIR   the engine's Cargo workspace, if not ../engine
  EUETS_NO_CARGO=1   do not run cargo: use the library already in python/quant_cbam
                     (as left there by scripts/build-python.sh)

The wheel is tagged for this platform, because it holds a compiled library.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path
from platform import machine

from setuptools import setup
from setuptools.command.bdist_wheel import bdist_wheel  # setuptools 70.1 or later (pyproject.toml)
from setuptools.command.build_py import build_py
from setuptools.command.sdist import sdist
from setuptools.dist import Distribution

HERE = Path(__file__).resolve().parent


def library_name() -> str:
    if sys.platform == "darwin":
        return "libeuets_c.dylib"
    if sys.platform in ("win32", "cygwin"):
        return "euets_c.dll"
    return "libeuets_c.so"


def engine_dir() -> Path:
    given = os.environ.get("EUETS_ENGINE_DIR")
    if given:
        return Path(given).resolve()
    bundled = HERE / "engine"
    return bundled if bundled.is_dir() else HERE.parent / "engine"


class SourceWithEngine(sdist):
    """Ship build inputs only. Never ship a native binary from the build host."""

    def make_release_tree(self, base_dir: str, files: list[str]) -> None:
        files = [f for f in files if not f.endswith((".dylib", ".so", ".dll"))]
        super().make_release_tree(base_dir, files)
        root = Path(base_dir)
        engine = engine_dir()
        (root / "engine").mkdir(exist_ok=True)
        for name in ("Cargo.toml", "Cargo.lock"):
            shutil.copyfile(engine / name, root / "engine" / name)
        for crate in (engine / "crates").iterdir():
            if not (crate / "Cargo.toml").is_file():
                continue
            dest = root / "engine/crates" / crate.name
            dest.mkdir(parents=True, exist_ok=True)
            for name in ("Cargo.toml", "build.rs", "README.md"):
                if (crate / name).is_file():
                    shutil.copyfile(crate / name, dest / name)
            for name in ("src", "examples", "data"):
                if (crate / name).is_dir():
                    shutil.copytree(crate / name, dest / name, dirs_exist_ok=True)
        for name in ("LICENSE-MIT", "LICENSE-APACHE"):
            shutil.copyfile(engine.parent / name, root / name)


def build_engine() -> Path:
    """Builds the library with cargo and returns its path in the package."""
    name = library_name()
    target = HERE / "quant_cbam" / name
    if os.environ.get("EUETS_NO_CARGO") == "1":
        if not target.exists():
            sys.exit(
                f"EUETS_NO_CARGO=1 but {target} is missing: run scripts/build-python.sh first, or unset EUETS_NO_CARGO."
            )
        return target
    engine = engine_dir()
    if not (engine / "Cargo.toml").exists():
        if target.exists():
            return target  # an unpacked source tree that already holds the library
        sys.exit(
            f"quant_cbam: the engine's sources are not at {engine}. Install from a checkout of the repository "
            "(uv pip install ./python), or set EUETS_ENGINE_DIR to the engine's Cargo workspace."
        )
    cargo = shutil.which("cargo")
    if cargo is None:
        sys.exit(
            "quant_cbam: cargo was not found. The engine is Rust: install it from https://rustup.rs (1.82 or later), then install again."
        )
    command = [cargo, "build", "--release", "--locked", "-p", "euets-c"]
    print("quant_cbam: building the engine:", " ".join(command[1:]), f"(in {engine})", flush=True)
    subprocess.run(command, cwd=engine, check=True)
    built = Path(os.environ.get("CARGO_TARGET_DIR") or engine / "target") / "release" / name
    if not built.is_absolute():
        built = engine / built
    if not built.exists():
        sys.exit(f"quant_cbam: cargo finished but {built} is missing.")
    partial = target.with_name(name + ".new")
    shutil.copyfile(built, partial)
    os.replace(partial, target)  # a running Python keeps the library it loaded
    return target


class BuildWithEngine(build_py):
    def run(self) -> None:
        build_engine()
        super().run()


class BinaryDistribution(Distribution):
    """The wheel holds a compiled library, so it is tagged for this platform, not py3-none-any."""

    def has_ext_modules(self) -> bool:
        return True


class PlatformWheel(bdist_wheel):
    """Python calls the library through ctypes, not the CPython ABI: one wheel serves every Python 3 on a platform."""

    def get_tag(self) -> tuple[str, str, str]:
        _, _, platform = super().get_tag()
        # A universal Python can load either architecture. Cargo builds
        # for the current host only, so promise only that architecture.
        if sys.platform == "darwin" and platform.endswith("_universal2"):
            platform = platform.removesuffix("universal2") + machine()
        return "py3", "none", platform


setup(
    cmdclass={"build_py": BuildWithEngine, "bdist_wheel": PlatformWheel, "sdist": SourceWithEngine},
    distclass=BinaryDistribution,
)
