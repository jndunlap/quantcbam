"""Breaks one rule of the public primitives at a time and confirms the Rust tests fail.

    python3 engine/tools/break_primitives.py [--list] [NAME ...]

The primitives the Python package exposes are computed in engine/crates/euets-fixing
(working_days.rs and holding.rs): price_in_force, required_holding, last_week_of_quarter, surrender_due, repurchase_cap and
holding_split and split_lots. Each entry below is a plausible regulatory mistake: the correct text and the
wrong text put in its place. The tests of euets-fixing, and the cross-check of the
functions against the account machine (cbam-engine tests/obligation.rs), run on the copy;
at least one must fail. A mistake that survives, or one that does not build, fails the
check. Line coverage cannot show this: holding.rs was fully covered while three of these
survived.

The copy is one temporary workspace, so each mistake rebuilds only euets-fixing and what
uses it. The repository is never written to. Other arguments select mistakes by substring.
"""
import argparse
import os
import concurrent.futures
import fcntl
import pathlib
import subprocess
import sys
import time

ENGINE = pathlib.Path(__file__).resolve().parent.parent
H = "euets-fixing/src/holding.rs"
F = "euets-fixing/src/lib.rs"
M = "euets-fixing/src/market.rs"

# name, file under engine/crates, the text as it is, the text as the mistake has it.
MISTAKES = [
    ("versions: leak yesterday's row on replacement day", "cbam-engine/src/history.rs", "cutoff < end", "cutoff <= end"),
    ("versions: ignore account", "cbam-engine/src/history.rs", "entry(r.account)", "entry(1)"),
    ("versions: sale starts a day early", "cbam-engine/src/history.rs", "date < 20270201", "date < 20270131"),
    ("offset: count weekends backwards", "euets-fixing/src/working_days.rs", "if !self.works(day) {", "if false {"),
    ("last decision: exclude quarter end", H,
     "while at <= end {\n                if (at == day", "while at < end {\n                if (at == day"),
    ("replay: clip sale dates to live opening", "euets-fixing/src/working_days.rs",
     "if self.replay { effective } else { opening }", "if self.replay { opening } else { opening }"),
    ("replay: apply live first-week split", "euets-fixing/src/lib.rs",
     "boundary_week: BoundaryWeek::ByEnd,", "boundary_week: BoundaryWeek::Split,"),
    ("price in force: applies on publication day", "euets-fixing/src/working_days.rs",
     "let mut effective = release.plus(1);", "let mut effective = release;"),
    ("price dates: publication one day late", "euets-fixing/src/working_days.rs",
     "published_on: release.to_string()", "published_on: release.plus(1).to_string()"),
    ("price dates: sales open one day early", "euets-fixing/src/working_days.rs",
     "let opening = Day::ymd(2027, 2, 1);", "let opening = Day::ymd(2027, 1, 31);"),
    ("price dates: start on publication", "euets-fixing/src/working_days.rs",
     "effective.max(opening)", "release.max(opening)"),
    ("price dates: exclude the last day", "euets-fixing/src/working_days.rs",
     "payable.then(|| end.to_string())", "payable.then(|| end.plus(-1).to_string())"),
    ("payment: change on release", "euets-fixing/src/working_days.rs",
     "self.advance_until(next, 1,", "self.advance_until(next, 0,"),
    ("payment: count holidays as working days", "euets-fixing/src/working_days.rs",
     "if self.works(day) {", "if day < day.monday().plus(5) {"),
    ("payment: on the last payable day is late", "euets-fixing/src/working_days.rs",
     "Ok(fill <= end)", "Ok(fill < end)"),
    ("payment: accept a day late", "euets-fixing/src/working_days.rs",
     "Ok(fill <= end)", "Ok(fill <= end.plus(1))"),
    ("payment: ignore today's lag", H,
     "!self.can_buy(day, fill_lag, end)?", "!self.can_buy(day, 0, end)?"),
    ("payment: ignore next week's lag", H,
     "!self.can_buy(d, fill_lag, end)?", "!self.can_buy(d, 0, end)?"),
    # R-26: the order placed on the decision day, Art. 13(1) unchecked.
    ("payment: place on the decision day", H,
     "if self.order_valid(&at.to_string(), &fill.to_string())? {", "if true {"),
    ("payment: a fill after quarter end still buys", H,
     ".is_some_and(|(_, fill)| fill <= end))", ".is_some())"),
    # Not planted: holding back to a weekend or holiday (`if at == day || self.works(at)` to
    # `if true`). It changes no answer: such a day is in the sale window of the working day
    # before it, and its fill is that day's, so the earlier day is found first.
    # required_holding (account D1, D3, R7; Art. 22(2), 22(2a))
    # Not planted: `mass <= THRESHOLD_KG` to `<`. It changes no answer: the mass before the
    # quarter is never more than the year's, so `before <= THRESHOLD_KG` already gives 0.
    ("required holding: no grace when exactly 50 tonnes came before the quarter", H,
     "|| before <= THRESHOLD_KG", "|| before < THRESHOLD_KG"),
    ("required holding: an import on the quarter's last day is left out", H,
     "if date < january || date > end {", "if date < january || date >= end {"),
    ("required holding: an import on 1 January is left out", H,
     "if date < january || date > end {", "if date <= january || date > end {"),
    ("required holding: an import on the quarter's first day counts as before it", H,
     "        if date < opens {", "        if date <= opens {"),
    ("required holding: rounds down", H,
     "u64::try_from(share.div_ceil(100)).map_err(|_| overflow())\n}",
     "u64::try_from(share / 100).map_err(|_| overflow())\n}"),
    ("required holding: checks start in 2026", H,
     "if year < HOLDING_FROM_YEAR || mass", "if year < FIRST_IMPORT_YEAR || mass"),
    ("required holding: the quarter ends a day early in June", H,
     "if matches!(last, 3 | 12) { 31 } else { 30 }", "if matches!(last, 3 | 12) { 31 } else { 29 }"),
    # surrender_due (D1, D2; Art. 22(1))
    ("surrender due: liable at exactly 50 tonnes", H,
     "let liable = mass > THRESHOLD_KG;", "let liable = mass >= THRESHOLD_KG;"),
    ("surrender due: an explicitly declared zero is ignored", H,
     "certificates: if liable { declared.unwrap_or(base) } else { 0 },",
     "certificates: if liable { declared.filter(|&d| d > 0).unwrap_or(base) } else { 0 },"),
    ("surrender due: a declaration makes a year under the threshold liable", H,
     "certificates: if liable { declared.unwrap_or(base) } else { 0 },",
     "certificates: if liable || declared.is_some() { declared.unwrap_or(base) } else { 0 },"),
    ("surrender due: the deadline is in the import year", H,
     "        deadline: Day::ymd(next, 9, 30).to_string(),",
     "        deadline: Day::ymd(year, 9, 30).to_string(),"),
    ("surrender due: an import on 31 December is left out of the year", H,
     "if date < first || date > last {", "if date < first || date >= last {"),
    # repurchase_cap (D4; Art. 23(2), 22(2a))
    ("repurchase cap: an exempt year refunds before it ends", H,
     "    } else if today.parts().0 > year {", "    } else if today.parts().0 >= year {"),
    ("repurchase cap: an import on 30 September counts as a fourth-quarter crossing", H,
     "if date <= september {",
     "if date < september {"),
    ("repurchase cap: a fourth-quarter crosser keeps a cap", H,
     "let crossed_in_q4 = mass > THRESHOLD_KG && through_september <= THRESHOLD_KG;",
     "let crossed_in_q4 = false;"),
    ("repurchase cap: exactly 50 tonnes by September is a fourth-quarter crossing too late", H,
     "&& through_september <= THRESHOLD_KG;", "&& through_september < THRESHOLD_KG;"),
    ("repurchase cap: the cap rounds down", H,
     "        u64::try_from(share.div_ceil(100)).map_err(|_| overflow())?\n",
     "        u64::try_from(share / 100).map_err(|_| overflow())?\n"),
    ("repurchase cap: more than was bought", H,
     "Ok(cap.min(bought).saturating_sub(repurchased))", "Ok(cap.saturating_sub(repurchased))"),
    ("repurchase cap: what was sold back is not taken off", H,
     "Ok(cap.min(bought).saturating_sub(repurchased))", "Ok(cap.min(bought))"),
    ("repurchase cap: imports after the request change the answer", H,
     "through.min(Day::ymd(year, 12, 31))", "Day::ymd(year, 12, 31)"),
    # split_lots (account section 11, several lots; the choice of lots is the caller's)
    ("split lots: FIFO surrenders the newest lot first", H,
     "LotChoice::Fifo => order.sort_by_key(|&i| (keys[i].0, i)),",
     "LotChoice::Fifo => order.sort_by_key(|&i| (std::cmp::Reverse(keys[i].0), i)),"),
    ("split lots: ties go to the lot given last", H,
     "LotChoice::Fifo => order.sort_by_key(|&i| (keys[i].0, i)),",
     "LotChoice::Fifo => order.sort_by_key(|&i| (keys[i].0, std::cmp::Reverse(i))),"),
    ("split lots: the dearest are surrendered first", H,
     "LotChoice::CheapestSurrendered => order.sort_by_key(|&i| (keys[i].1, keys[i].0, i)),",
     "LotChoice::CheapestSurrendered => order.sort_by_key(|&i| (std::cmp::Reverse(keys[i].1), keys[i].0, i)),"),
    ("split lots: the cheapest are sold back first", H,
     "order.sort_by_key(|&i| (std::cmp::Reverse(keys[i].1), keys[i].0, i));",
     "order.sort_by_key(|&i| (keys[i].1, keys[i].0, i));"),
    ("split lots: the sell-back cap is ignored", H,
     "hand_out(&mine, &excess, cap(p, total, &request_by)?)",
     "hand_out(&mine, &excess, cap(p, total, &request_by)?.max(total))"),
    ("split lots: the cap is taken on 30 September", H,
     'let request_by = format!("{next:04}-10-31");', 'let request_by = format!("{next:04}-09-30");'),
    ("split lots: every purchase year uses the import year's cap", H,
     "hand_out(&mine, &excess, cap(p, total, &request_by)?)",
     "hand_out(&mine, &excess, cap(year, total, &request_by)?)"),
    # holding_split (account section 11; Art. 23(3), 24(1))
    ("holding split: a purchase on 30 September is refused", H,
     "|| (y, m, d) > (next, 9, 30)", "|| (y, m, d) >= (next, 9, 30)"),
    ("holding split: opening day is refused", H,
     "if (y, m, d) < first", "if (y, m, d) <= first"),
    ("holding split: January sales before opening", H, ".max((2027, 2, 1))", ".max((2027, 1, 31))"),
    ("versions: disregard ordinary purchases", "cbam-engine/src/history.rs", ".min(purchases)", ".max(purchases)"),
    ("holding split: a lot expires in the surrender year", H,
     '        at_risk_until: format!("{expiry_year:04}-09-30"),',
     '        at_risk_until: format!("{next:04}-09-30"),'),
    ("holding split: cancellation counts from the import year, not the purchase", H,
     'cancelled_on: format!("{expiry_year:04}-11-01")',
     'cancelled_on: format!("{}-11-01", year + 2)'),
    ("holding split: last surrender counts from import year", H,
     'at_risk_until: format!("{expiry_year:04}-09-30")',
     'at_risk_until: format!("{}-09-30", year + 2)'),
    ("holding split: no later surrender for a next-year purchase", H,
     'let expiry_year = windows[i].1;', 'let expiry_year = year + 2;'),
    ("holding split: re-use the cap on every lot", H,
     "refundable[i] = take;", "refundable[i] = excess[i].min(total);"),
    ("holding split: the sell-back deadline is 30 September", H,
     'sell_back_by: request_by.clone(),', 'sell_back_by: format!("{next:04}-09-30"),'),
    ("holding split: more is surrendered than is due", H,
     "hand_out(&order, &quantity, due()?.certificates)", "hand_out(&order, &quantity, u64::MAX)"),
    ("fixing: accept a future price", M, "r.date <= as_of", "r.date <= as_of.plus(1)"),
    ("fixing: omit a same-day auction", M, "r.date <= as_of", "r.date < as_of"),
    ("fixing: drop the first day", M, "r.date < p.start", "r.date <= p.start"),
    ("fixing: allow a duplicate platform", M, "if !seen.insert", "if false && !seen.insert"),
    ("fixing: skip a missing price", M, "else if !r.cancelled {", "else if false {"),
    ("fixing: ignore gaps", M, "if !allow_gaps {", "if false {"),
    ("fixing: ignore non-EUR currency", M, "if !a.currency.trim().is_empty()", "if false"),
    ("fixing: hide a same-day release", M, "if known <= as_of {", "if known < as_of {"),
    ("fixing: use the oldest correction", M, "*existing < known", "*existing > known"),
    ("fixing: allow an early publication", M, "if known <= p.end {", "if false {"),
    ("fixing: ignore auction volumes", F, ".checked_add(cents.times(row.volume))",
     ".checked_add(u128::from(cents.0))"),
    ("fixing: round halves to even", F, "e.volume, o.half_even)?", "e.volume, true)?"),
    ("fixing: prefer estimates to releases", F, "published.or(result.computed)", "result.computed.or(published)"),
    ("fixing: close a day late", F, "self.as_of >= p.end ||", "self.as_of > p.end ||"),
    ("fixing: refuse partial observations", F, "!(o.partial && e.volume != 0)", "true"),
    ("fixing: ignore cancellations", F, "o.reject_cancelled && !e.excluded.is_empty()", "false"),
    ("fixing: never carry", F, "e.volume == 0 && !cancelled", "e.volume == 0 && false"),
    ("fixing: ignore published carry", F, "published = self.published.get(&source).map(|c| c.0);",
     "published = None;"),
    ("fixing: allow pre-weekly carry", F, "if !old || o.carry_source != CarrySource::WeeklyOnly", "if true"),
    ("fixing: drop the split at 2027", F, "result.period.start = p.start.max(first);",
     "result.period.start = p.start;"),
    ("fixing: end-based strip membership", F, "if day < p.start && !o.any_day", "if false"),
    ("fixing: sum instead of averaging weeks", F, "rounded(sum, count, true)", "rounded(sum, 1, true)"),
    ("fixing: half-even tie goes down", "euets-fixing/src/units.rs", "q % 2 == 1", "false"),
    ("fixing: half-up tie goes down", "euets-fixing/src/units.rs", "!even || q % 2 == 1", "even && q % 2 == 1"),
    # last_week_of_quarter (a convention)
    ("last week: from 2026", H,
     "if day.parts().0 < HOLDING_FROM_YEAR {", "if day.parts().0 < FIRST_IMPORT_YEAR {"),
    ("last week: skip a decision on the quarter end", H,
     "while next <= end {", "while next < end {"),
]

# Every test of euets-fixing and the lifecycle tests, the quickest first: a mistake stops at
# the first command that fails, so the replay of the account model's cases (seconds without
# optimisation) runs only for a mistake the others miss.
COMMANDS = [
    ["cargo", "test", "-q", "-p", "euets-fixing", "--lib", "--test", "fixing", "--test", "primitives",
     "--test", "tlc_cases"],
    ["cargo", "test", "-q", "-p", "cbam-engine", "--test", "obligation", "--test", "history"],
    ["cargo", "test", "-q", "-p", "euets-fixing", "--test", "account_cases"],
    ["cargo", "test", "-q", "-p", "euets-fixing", "--doc"],
]


def run(work, command):
    done = subprocess.run(command, cwd=work, capture_output=True, text=True)
    return done.returncode, done.stdout + done.stderr


def failing_test(output):
    if "test result: FAILED." not in output:
        return None
    for line in output.splitlines():
        if line.endswith(" --- FAILED"):
            return line[:-len(" --- FAILED")]
        if line.startswith("test ") and line.endswith("FAILED"):
            return line[5:-7].strip()
    return None


def refresh(work):
    """Makes work a copy of the workspace, touching only the files that differ, so its own
    build directory stays valid for everything else."""
    wanted = {}
    for top in ("crates", "scenarios"):
        for path in (ENGINE / top).rglob("*"):
            if path.is_file() and "target" not in path.relative_to(ENGINE).parts:
                wanted[path.relative_to(ENGINE)] = path.read_bytes()
    wanted[pathlib.Path("Cargo.lock")] = (ENGINE / "Cargo.lock").read_bytes()
    # Without optimisation: each single-line mistake rebuilds these two crates.
    wanted[pathlib.Path("Cargo.toml")] = (ENGINE / "Cargo.toml").read_bytes() + (
        b"\n[profile.test.package.euets-fixing]\nopt-level = 0\n"
        b"\n[profile.test.package.cbam-engine]\nopt-level = 0\n")
    for top in ("crates", "scenarios"):
        for path in (work / top).rglob("*") if (work / top).exists() else ():
            if path.is_file() and path.relative_to(work) not in wanted:
                path.unlink()
    for rel, data in wanted.items():
        path = work / rel
        if not path.is_file() or path.read_bytes() != data:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)


def try_all(work, mistakes):
    """(name, the test that caught it or None) for each mistake, one at a time in work."""
    outcomes = []
    for name, file, right, wrong in mistakes:
        path = work / "crates" / file
        saved = path.read_text()
        if saved.count(right) != 1:
            sys.exit(f"{name}: expected exactly one match in {file}")
        path.write_text(saved.replace(right, wrong))
        caught = None
        try:
            for command in COMMANDS:
                code, out = run(work, command)
                if code == 0:
                    continue
                caught = failing_test(out)
                if code != 101 or not caught:
                    sys.exit(f"{name}: failure outside a test, no credit:\n{out[-2000:]}")
                break
        finally:
            path.write_text(saved)
        outcomes.append((name, caught))
    return outcomes


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--list", action="store_true", help="print the mistakes and stop")
    parser.add_argument("--jobs", type=int, default=min(6, os.cpu_count() or 1),
                        help="copies of the workspace to plant in at once")
    parser.add_argument("only", nargs="*")
    args = parser.parse_args()
    chosen = [m for m in MISTAKES if not args.only or any(o in m[0] for o in args.only)]
    if not chosen:
        parser.error("no mistakes matched")
    if args.list:
        for name, *_ in chosen:
            print(name)
        return 0
    started = time.time()
    # The copies live under engine/target, kept between runs so each builds only what changed
    # since the last one; a lock keeps two runs out of each other's copies.
    home = ENGINE / "target" / "break-primitives"
    home.mkdir(parents=True, exist_ok=True)
    with open(home / "lock", "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        copies = [home / f"copy-{n}" for n in range(max(1, min(args.jobs, len(chosen))))]
        with concurrent.futures.ThreadPoolExecutor(len(copies)) as pool:
            list(pool.map(refresh, copies))
        for command in COMMANDS:
            code, out = run(copies[0], command)
            if code != 0:
                sys.exit(f"the unchanged copy fails {' '.join(command)}:\n{out[-2000:]}")
        print(f"ok: the unchanged copy passes ({time.time() - started:.0f}s)", flush=True)
        groups = [chosen[n::len(copies)] for n in range(len(copies))]
        with concurrent.futures.ThreadPoolExecutor(len(copies)) as pool:
            outcomes = [o for group in pool.map(lambda wg: try_all(*wg), zip(copies, groups)) for o in group]
        survived = 0
        for name, caught in sorted(outcomes, key=lambda o: [m[0] for m in chosen].index(o[0])):
            if caught:
                print(f"caught:   {name} ({caught})")
            else:
                survived += 1
                print(f"SURVIVED: {name}")
    if survived:
        print(f"{survived} of {len(chosen)} mistakes in the primitives not caught, {time.time() - started:.0f}s")
        return 1
    print(f"all {len(chosen)} mistakes in the primitives caught, {time.time() - started:.0f}s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
