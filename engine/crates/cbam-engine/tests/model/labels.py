"""Specialise the finite choices in MCNext so TLC writes arguments in DOT.

Only handle the forms in the three graph configurations. Keep the original
rules, guards and MCNext. For state-dependent ranges, enumerate up to the
configuration bound and retain the actual membership test in the action.
"""
import itertools
import pathlib
import re
import shutil
import sys


def domain(expr, cfg):
    if expr in cfg and isinstance(cfg[expr], list):
        return cfg[expr]
    if expr in ("LotIds", r"Years \X Prices"):
        return list(itertools.product(cfg["Years"], cfg["Keys" if expr == "LotIds" else "Prices"]))
    lo, hi = expr.split("..")
    # Held lots cannot exceed purchases in their vintage. Bounded caps
    # marginCall and loan in every explored source state.
    bound = {
        "(MaxBought - years[year].bought)": "MaxBought",
        "lots[l]": "MaxBought",
        "lots[lot]": "MaxBought",
        "marginCall": "MaxCash",
        "loan": "MaxLoan",
    }.get(hi, hi)
    return [str(i) for i in range(int(lo), cfg[bound] + 1)]


def specialise(name, body, cfg):
    bindings = {}
    guards = []
    while body.startswith(r"\E "):
        choices, body = body[3:].split(" : ", 1)
        # TLA+ permits grouped names, e.g. y, ey \in Years.
        while choices:
            names, rest = choices.split(r" \in ", 1)
            expr, _, choices = rest.partition(", ")
            for var in names.split(", "):
                bindings[var] = domain(expr, cfg)
                # An integer range as two comparisons: the same test, which warpspec's compiled
                # engines accept when a bound is only known at run time (lots[l]).
                lo, dots, hi = expr.partition("..")
                guards.append(rf"{lo} <= {var} /\ {var} <= {hi}" if dots else rf"{var} \in {expr}")
    if body.startswith("/\\ "):
        body = body[3:]
    definitions, labels = [], []
    for values in itertools.product(*bindings.values()):
        args = dict(zip(bindings, values))

        def substitute(match):
            value = args.get(match[1], match[1])
            if isinstance(value, tuple):
                return value[int(match[2]) - 1] if match[2] else f"<<{value[0]}, {value[1]}>>"
            return value

        # Label the actual rule call, in formal argument order (which
        # need not be the order of the existential quantifiers).
        action = re.sub(r"\b(\w+)\b(?:\[([12])\])?", substitute, r" /\ ".join(guards + [body]))
        call = re.search(r'(\w+)\(([^()]+)\)$', action)
        if not call or not bindings:
            raise ValueError(f"unsupported {name}: {body}")
        params = [p.strip() for p in call[2].split(",")]
        if not all(re.fullmatch(r'\d+|"Q[1234][ab]?"', p) for p in params):
            raise ValueError(f"expected concrete rule arguments: {call[0]}")
        label = "_".join([call[1]] + [p.strip('"') for p in params])
        definitions.append(f"{label} == {action}")
        labels.append(label)
    if not labels:
        # A choice over an empty set (HoldingLots = {}): the rule is never offered.
        return f"{name} == FALSE"
    return "\n".join(definitions + [name + " == " + r" \/ ".join(labels)])


def generate(module, config, work):
    for path in pathlib.Path().glob("*.tla"):
        shutil.copy(path, work)
    shutil.copy(config, work)
    cfg = {}
    for key, value in re.findall(r"^\s*(\w+) = (\{[^}]*\}|\d+)", pathlib.Path(config).read_text(), re.M):
        if value.startswith("{"):
            cfg[key] = [v.strip() for v in value[1:-1].split(",") if v.strip()]
        else:
            cfg[key] = int(value)
    source = pathlib.Path(module).read_text()
    prefix, rest = source.split("MCNext ==", 1)
    for name in re.findall(r"\b\w+Some\b", rest.split("MCSpec ==")[0]):
        pattern = rf"^{name} ==[^\n]*(?:\n +[^\n]+)*"
        original = re.search(pattern, prefix, re.M)[0]
        body = " ".join(original.split("==", 1)[1].split())
        prefix = prefix.replace(original, specialise(name, body, cfg))
    (work / module).write_text(prefix + "MCNext ==" + rest)


if __name__ == "__main__":
    generate(sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]))
