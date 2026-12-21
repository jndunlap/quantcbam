"""The lag strategy: each week, buy this quarter's CBAM certificates now, or wait?

The certificate price is last week's auction average, so it lags the market. When it sits far
enough below today's EUA price, buy the certificates and unwind the futures hedge.

    strategy = LagStrategy(required_discount=Decimal("1.00"))
    for week in history.weeks():          # each week holds only what was known that day
        decision = strategy.decide(week)

The figures under "Your data" are illustrative only, so the example runs; replace them with your
own auctions, imports, futures settlements and cost of carry.

    PYTHONPATH=python python3 python/examples/lag_strategy.py
"""

from __future__ import annotations

import datetime
from collections.abc import Iterator, Mapping
from dataclasses import dataclass, field
from decimal import Decimal

import quant_cbam as qc


@dataclass(frozen=True)
class Buy:
    quantity: int       # CBAM certificates to buy; sell the same in EUA futures
    price: Decimal      # EUR per certificate
    discount: Decimal   # EUR per certificate saved against today's EUA price


@dataclass(frozen=True)
class Wait:
    reason: str


@dataclass(frozen=True)
class Week:
    """One decision day and what was known on it, nothing later."""

    as_of: datetime.date
    auctions: tuple[qc.Auction, ...]        # auctions held up to as_of
    obligation: qc.Obligation               # imports booked by as_of, plus those planned for the quarter
    eua_futures_price: Decimal           # EUR per allowance, today's settlement
    cost_of_carry: Decimal               # EUR per allowance, from today to the futures' expiry
    holidays: tuple[datetime.date, ...]  # Commission holidays


@dataclass
class LagStrategy:
    """Each week: buy this quarter's CBAM certificates now, or wait?

    The certificate price is last week's auction average, so it lags
    the market. When it sits far enough below today's EUA price, buy
    the certificates and unwind the futures hedge.
    """

    required_discount: Decimal           # EUR per certificate worth acting on
    held: int = 0                        # certificates bought so far
    saving: Decimal = Decimal("0")       # EUR saved against the EUA price, so far

    def decide(self, week: Week) -> Buy | Wait:
        try:
            certificate_price = qc.price(week.auctions, week.as_of, holidays=week.holidays, typed=True).value
        except qc.MissingFixing as no_price:
            if no_price.detail["reason"] == "auctions_missing":   # short data is an error, not a reason to wait
                raise
            return Wait("no certificate price on sale today")   # holidays, or before 5 January 2027
        minimum_holding     = qc.holding(week.obligation, week.as_of, supplied=True)   # the 50% rule
        certificates_to_buy = minimum_holding - self.held

        eua_price_today = week.eua_futures_price - week.cost_of_carry
        discount        = eua_price_today - certificate_price

        if certificates_to_buy <= 0:
            return Wait("already hold the quarter-end minimum")

        if qc.last_week(week.as_of, holidays=week.holidays):
            return self.buy(certificates_to_buy, certificate_price, discount)

        if discount > self.required_discount:
            return self.buy(certificates_to_buy, certificate_price, discount)

        return Wait("discount too small to act on yet")

    def buy(self, quantity: int, price: Decimal, discount: Decimal) -> Buy:
        self.held   += quantity
        self.saving += quantity * discount
        return Buy(quantity, price, discount)


@dataclass(frozen=True)
class History:
    """Your recorded data. ``weeks()`` gives each decision day only what was known that day."""

    decision_days: tuple[datetime.date, ...]
    auctions: tuple[qc.Auction, ...]
    imports: tuple[qc.Import, ...]          # imports as booked, on their customs date
    planned: tuple[qc.Import, ...]          # imports planned, known from the start of the year
    eua_futures: Mapping[datetime.date, Decimal]
    cost_of_carry: Mapping[datetime.date, Decimal]
    holidays: tuple[datetime.date, ...] = field(default=())

    def weeks(self) -> Iterator[Week]:
        for day in self.decision_days:
            booked = [m for m in self.imports if m.date <= day]
            still_planned = [m for m in self.planned if m.date > day]
            yield Week(
                as_of=day,
                auctions=tuple(a for a in self.auctions if a.date <= day),
                obligation=qc.Obligation(booked + still_planned),
                eua_futures_price=self.eua_futures[day],
                cost_of_carry=self.cost_of_carry[day],
                holidays=self.holidays,
            )


# ---- Your data (illustrative) ---------------------------------------------------

wednesdays = tuple(datetime.date(2027, 4, 7) + datetime.timedelta(weeks=n) for n in range(13))  # Q2 2027
history = History(
    decision_days=wednesdays,
    auctions=tuple(
        qc.Auction(datetime.date(2027, 3, 29) + datetime.timedelta(days=n), Decimal("80.00"), 1000)
        for n in range(94)
        if n % 7 < 5  # every weekday from Monday 29 March to Wednesday 30 June
    ),
    imports=(
        qc.Import(datetime.date(2027, 1, 15), mass_kg=80_000, certificates=4_000),
        qc.Import(datetime.date(2027, 5, 15), mass_kg=40_000, certificates=2_000),
    ),
    planned=(qc.Import(datetime.date(2027, 5, 15), mass_kg=40_000, certificates=2_000),),
    eua_futures={d: Decimal("81.20") for d in wednesdays},
    cost_of_carry={d: Decimal("0.40") for d in wednesdays},
)

if __name__ == "__main__":
    strategy = LagStrategy(required_discount=Decimal("1.00"))
    for week in history.weeks():
        print(week.as_of, strategy.decide(week))
    print("held", strategy.held, "saving EUR", strategy.saving)
