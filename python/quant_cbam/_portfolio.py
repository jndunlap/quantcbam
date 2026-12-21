"""Per-declarant histories. IDs stay local, quantities and rules stay in Rust."""

from __future__ import annotations

import ctypes
from array import array
from collections.abc import Mapping
from typing import Any

from . import InputError, InvalidInput, Refused, _check, _day, _import_row, _native, _whole, _ymd
from ._prepared import Prepared
from ._workflow import _AccountHoldings, _columns

_ACTIONS = {"authorise": 3, "buy": 4, "declare": 5, "surrender": 6, "repurchase": 7}
_REASONS = ("available", "closed", "no_inventory", "cap_exhausted", "surrender_pending")


def _rows(table: Any) -> Any:
    if isinstance(table, Mapping):
        _, rows = _columns(dict(table))
        return rows
    if hasattr(table, "to_dicts"):
        return table.to_dicts()
    if hasattr(table, "to_pylist"):
        return table.to_pylist()
    if hasattr(table, "columns") and hasattr(table, "to_dict"):
        return table.to_dict("records")
    return table


def _id(value: Any, name: str) -> str | int:
    if isinstance(value, str) and value.strip():
        return value
    if type(value) is int:
        return value
    if hasattr(value, "__index__") and not isinstance(value, bool):
        return int(value)
    raise InvalidInput(f"{name} requires a nonempty string or an integer.", {"column": name})


def _event(row: Any, i: int, table: str, token: int) -> _native.Event:
    fields = row if isinstance(row, Mapping) else {}
    if table == "withdrawals":
        when = _ymd(_day(fields.get("known_on"), "known_on"))
        return _native.Event(0, when, when, 0, 0, 0, token)
    if table == "events":
        action = fields.get("action")
        if not isinstance(action, str) or action not in _ACTIONS:
            raise InvalidInput("Use authorise, buy, declare, surrender or repurchase.")
        date = _ymd(_day(fields.get("date"), "date"))
        when = _ymd(_day(fields["known_on"], "known_on")) if "known_on" in fields else date
        year = _whole(fields.get("import_year"), "import_year", 2026) if action == "surrender" else 0
        vintage = _whole(fields.get("vintage", 0), "vintage") if action in ("buy", "surrender", "repurchase") else 0
        if year > 9999 or vintage > 9999:
            raise InvalidInput("Use four-digit years.")
        lot = _whole(fields.get("lot"), "lot") if action in ("buy", "surrender", "repurchase") else 0
        quantity = 0 if action == "authorise" else _whole(fields.get("quantity"), "quantity")
        return _native.Event(_ACTIONS[action], date, when, year, vintage, 0, token, lot, 0, quantity)
    item = _import_row(row, i)
    if table == "forecast" and item.known_on is None:
        raise InvalidInput("Forecasts require known_on.")
    return _native.Event(
        1 if table == "imports" else 2,
        _ymd(item.date),
        _ymd(item.known_on or item.date),
        0,
        0,
        0,
        token,
        0,
        item.mass_kg,
        item.certificates,
    )


def _extend(parent: Prepared, events: list[_native.Event]) -> Prepared:
    data = (_native.Event * len(events))(*events)
    handle = ctypes.c_void_p()
    _check(_native.lib.ets_history(parent._handle, data, len(events), ctypes.byref(handle)))
    child = object.__new__(Prepared)
    child._as_if = parent._as_if
    child._own(handle)
    return child


def statement(book: Prepared, as_of: Any, import_year: Any, vintage: Any) -> dict[str, Any]:
    when = _day(as_of, "as_of")
    y = _whole(import_year, "import_year", 2026)
    v = _whole(vintage, "vintage", 2026)
    if max(y, v) > 9999:
        raise InvalidInput("Use four-digit years.")
    result = _native.Balance()
    _check(_native.lib.ets_statement(book._handle, _ymd(when), y, v, ctypes.byref(result)))
    return dict(
        as_of=when.isoformat(),
        import_year=y,
        vintage=v,
        reason=_REASONS[result.reason],
        **{k: getattr(result, k) for k, *_ in result._fields_ if k != "reason"},
    )


def _finish(results: list[Any], rows: list[dict[str, Any]], strict: bool, many: bool) -> Any:
    for i, result in enumerate(results):
        if isinstance(result, Refused):
            result.error.detail["account_id"] = rows[i]["account_id"]
            if many:
                result.error.detail["batch_index"] = i
            if strict or not many:
                raise result.error
    return results if many else results[0]


def _with_balance(report: Any, balance: Any) -> Any:
    if isinstance(report, Refused):
        return report
    held = _whole(balance, "balance")
    report.update(balance=held, shortfall=max(0, report["quantity"] - held))
    return report


def _unknown(name: Any) -> InvalidInput:
    return InvalidInput(
        f"Unknown account_id {name!r}. Select one of book.accounts.",
        {"account_id": name, "column": "account_id", "reason": "unknown_account"},
    )


class Portfolio:
    """Isolated Article 22 snapshots and dated certificate actions. Create via prepare."""

    def __init__(self, base: Prepared, by: str | None, key: str | None):
        if any(x is not None and (not isinstance(x, str) or not x.strip()) for x in (by, key)) or (by and by == key):
            raise InvalidInput("Choose separate nonempty account and record column names.")
        self._market = base
        self._by = by
        self._key = key
        self._books: dict[Any, Prepared] = {}
        self._keys: dict[Any, int] = {}

    @property
    def accounts(self) -> tuple[Any, ...]:
        """Account IDs in first appearance order."""
        return tuple(self._books)

    def for_account(self, account_id: Any = None) -> Prepared:
        """One account, including all its array methods."""
        name = _id(account_id, self._by) if self._by else account_id
        if name not in self._books:
            raise _unknown(name)
        return self._books[name]

    def append(self, imports: Any = (), *, forecast: Any = (), events: Any = (), withdrawals: Any = ()) -> Portfolio:
        """Create a new snapshot. Disclose a replacement by reusing its record key."""
        child = Portfolio(self._market, self._by, self._key)
        child._books = self._books.copy()
        child._keys = self._keys.copy()
        groups: dict[Any, list[_native.Event]] = {}
        for table, data in (
            ("imports", imports),
            ("forecast", forecast),
            ("events", events),
            ("withdrawals", withdrawals),
        ):
            for i, row in enumerate(_rows(data)):
                if (self._by or self._key) and not isinstance(row, Mapping):
                    raise InvalidInput("Keyed data requires named columns.")
                group = _id(row.get(self._by), self._by) if self._by else None
                token = 0
                if self._key:
                    identity = _id(row.get(self._key), self._key)
                    token = child._keys.setdefault(identity, len(child._keys) + 1)
                groups.setdefault(group, []).append(_event(row, i, table, token))
        if not self._by and not child._books:
            groups.setdefault(None, [])
        for name, entries in groups.items():
            child._books[name] = _extend(self._books.get(name, self._market), entries)
        return child

    def _group(self, rows: list[dict[str, Any]], results: list[Any]) -> dict[Any, list[int]]:
        groups: dict[Any, list[int]] = {}
        for i, row in enumerate(rows):
            name = row["account_id"]
            if name is not None:
                try:
                    name = row["account_id"] = _id(name, "account_id")
                except InputError as error:
                    results[i] = Refused(error)
                    continue
            if name not in self._books:
                results[i] = Refused(_unknown(name))
            else:
                groups.setdefault(name, []).append(i)
        return groups

    def _ask(self, method: str, account_id: Any, *, explain: bool = False, strict: bool = False, **params: Any) -> Any:
        if not isinstance(strict, bool) or not isinstance(explain, bool):
            raise InvalidInput("strict and explain must be True or False.")
        many, rows = _columns(dict(account_id=account_id, **params))
        results: list[Any] = [None] * len(rows)
        for name, indices in self._group(rows, results).items():
            book = self._books[name]
            if method == "account":
                for i in indices:
                    try:
                        results[i] = dict(account_id=name, **statement(book, **{k: rows[i][k] for k in params}))
                    except InputError as error:
                        results[i] = Refused(error)
                continue
            args = {k: [rows[i][k] for i in indices] if many else rows[indices[0]][k] for k in params}
            query = getattr(book, method)
            try:
                answer = query(**args, explain=explain)
                answers = answer if many else [answer]
            except InputError as error:
                # A malformed column can fail before native per-row evaluation.
                # Retry just that group, then report in the original input order.
                if not many:
                    answers = [Refused(error)]
                else:
                    answers = []
                    for i in indices:
                        try:
                            answers.append(query(**{k: rows[i][k] for k in params}, explain=explain))
                        except InputError as refusal:
                            answers.append(Refused(refusal))
            for i, value in zip(indices, answers):
                if isinstance(value, dict):
                    value["account_id"] = name
                results[i] = value
        return _finish(results, rows, strict, many)

    def holding(
        self, as_of: Any, *, account_id: Any = None, balance: Any = None, explain: bool = False, strict: bool = False
    ) -> Any:
        """Zip IDs and cutoffs. A supplied balance adds a projected shortfall."""
        if balance is None:
            return self._ask("holding", account_id, as_of=as_of, explain=explain, strict=strict)
        many, rows = _columns(dict(account_id=account_id, as_of=as_of, balance=balance))
        if not isinstance(strict, bool) or not isinstance(explain, bool):
            raise InvalidInput("strict and explain must be True or False.")
        if not many:
            return _with_balance(self._ask("holding", account_id, as_of=as_of, explain=True), balance)
        reports = self._ask("holding", [r["account_id"] for r in rows], as_of=[r["as_of"] for r in rows], explain=True)
        for i, row in enumerate(rows):
            try:
                reports[i] = _with_balance(reports[i], row["balance"])
            except InputError as error:
                reports[i] = Refused(error)
        return _finish(reports, rows, strict, many)

    def holding_all(self, as_of: Any, *, explain: bool = False) -> Mapping[Any, Any]:
        """Evaluate one shared date or schedule for each account independently."""
        from collections.abc import Iterable

        days = tuple(as_of) if isinstance(as_of, Iterable) and not isinstance(as_of, (str, bytes)) else as_of
        return _AccountHoldings({name: book.holding(days, explain=explain) for name, book in self._books.items()})

    def holding_array(self, as_of: Any, *, account_id: Any = None) -> array[int]:
        """Strict int64 counts. Use holding for per-row refusals."""
        values = self.holding(as_of, account_id=account_id, strict=True)
        if not isinstance(values, list):
            raise InvalidInput("Pass a column of dates or account IDs for array output.")
        return array("q", values)

    def surrender(self, import_year: Any, *, account_id: Any = None, **options: Any) -> Any:
        """Annual obligation per account."""
        return self._ask("surrender", account_id, import_year=import_year, **options)

    def repurchase(self, purchase_year: Any, *, account_id: Any = None, **options: Any) -> Any:
        """Remaining cap per account before eligibility checks."""
        return self._ask("repurchase", account_id, purchase_year=purchase_year, **options)

    def split(self, import_year: Any, *, account_id: Any = None, **options: Any) -> Any:
        """Independent lot calculations per account."""
        return self._ask("split", account_id, import_year=import_year, **options)

    def account(
        self, as_of: Any, *, import_year: Any, vintage: Any, account_id: Any = None, strict: bool = False
    ) -> Any:
        """Replay actual events, including surrender, return eligibility and expiry."""
        return self._ask("account", account_id, as_of=as_of, import_year=import_year, vintage=vintage, strict=strict)

    def price(self, as_of: Any, **options: Any) -> Any:
        """Shared auction history."""
        return self._market.price(as_of, **options)

    def working_day(self, day: Any, n: Any, **options: Any) -> Any:
        """Shared calendar."""
        return self._market.working_day(day, n, **options)

    def last_week(self, as_of: Any, **options: Any) -> Any:
        """Shared weekly decision schedule."""
        return self._market.last_week(as_of, **options)

    def order_valid(self, placed_on: Any, fill_on: Any, **options: Any) -> Any:
        """Shared sale windows."""
        return self._market.order_valid(placed_on, fill_on, **options)
