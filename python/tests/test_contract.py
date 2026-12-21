"""Release review tripwire. Print a candidate with PYTHONPATH=python python3 python/tests/test_contract.py."""

import dataclasses
import hashlib
import inspect
import re
import unittest
from pathlib import Path

import quant_cbam as qc

ROOT = Path(__file__).resolve().parents[2]


def signature(fn):
    sig = inspect.signature(fn)
    params = [param.replace(annotation=inspect.Parameter.empty) for param in sig.parameters.values()]
    return str(sig.replace(parameters=params, return_annotation=inspect.Signature.empty))


def contract():
    # These are source release versions. Installed wheels are checked separately.
    for file in ("python/pyproject.toml", "engine/Cargo.toml"):
        text = (ROOT / file).read_text(encoding="utf-8")
        version = re.search(r'^version = "([^"]+)"', text, re.MULTILINE)
        yield f"{file} {version[1]}"

    # Include all C prototypes, struct fields and constants, even those Python
    # doesn't load. Ignore comments, whitespace and compiler-specific pragmas.
    text = (ROOT / "cpp/include/quant_cbam.h").read_text(encoding="utf-8")
    body = text.split('extern "C" {', 1)[1].split('} /* extern "C" */', 1)[0]
    body = re.sub(r"/\*.*?\*/", "", body, flags=re.DOTALL)
    body = re.sub(r"^#(?!define ETS_).*", "", body, flags=re.MULTILINE)
    # Version consistency is checked by the ABI tests, once per release.
    body = re.sub(r"^#define ETS_ABI_VERSION.*", "", body, flags=re.MULTILINE)
    tokens = " ".join(re.findall(r"\w+|\S", body))
    yield f"C declarations {hashlib.sha256(tokens.encode()).hexdigest()}"

    public = {name: getattr(qc, name) for name in qc.__all__}
    public["prepare(events=...)"] = type(qc.prepare(events=[]))
    for name, item in sorted(public.items()):
        if not inspect.isclass(item):
            yield name + signature(item)
            continue
        if issubclass(item, Exception):
            yield f"{name}({item.__base__.__name__}) code={getattr(item, 'code', None)}"
        else:
            yield name + signature(item)
        if dataclasses.is_dataclass(item):
            yield name + " fields " + ", ".join(f.name for f in dataclasses.fields(item))
        for key, member in sorted(vars(item).items()):
            if key.startswith("_"):
                continue
            if isinstance(member, property):
                yield f"{name}.{key}"
            elif inspect.isfunction(member):
                yield f"{name}.{key}" + signature(member)


class ReleaseContract(unittest.TestCase):
    maxDiff = None

    def test_review_interface_changes(self):
        frozen = Path(__file__).with_name("contract.txt").read_text(encoding="utf-8")
        self.assertMultiLineEqual(
            frozen, "\n".join(contract()) + "\n", "Review compatibility before updating contract.txt"
        )


if __name__ == "__main__":
    print(*contract(), sep="\n")
