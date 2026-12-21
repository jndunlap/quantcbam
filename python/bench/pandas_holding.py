"""Independent pandas implementations for the synthetic single-year benchmark."""

import numpy as np
import pandas as pd

QUARTERS = np.array(["2027-01-01", "2027-04-01", "2027-07-01", "2027-10-01", "2028-01-01"], dtype="datetime64[ms]")
CALENDAR = pd.date_range("2027-01-01", periods=365, freq="D").as_unit("ms")


def frame(records):
    """Build the same input once, before timing, without requiring PyArrow."""
    return pd.DataFrame(
        {
            name: column.to_numpy().astype("datetime64[ms]") if name in ("date", "known_on") else column.to_numpy()
            for name, column in records.to_dict(as_series=True).items()
        },
        copy=False,
    )


def daily_totals(records, plans):
    """Return cumulative base and eligible prior mass for a single batch."""

    def bucket(values, dates):
        return values.groupby(dates, sort=False).sum().reindex(CALENDAR, fill_value=0).to_numpy()

    dates = records.date.to_numpy()
    known = records.known_on.to_numpy()
    next_quarter = QUARTERS[np.searchsorted(QUARTERS, dates, side="right")]
    prior = bucket(records.mass_kg, np.maximum(next_quarter, known)).cumsum()
    actual = bucket(records.certificates, np.maximum(dates, known))
    planned = plans.date.to_numpy()
    start = QUARTERS[np.searchsorted(QUARTERS, planned, side="right") - 1]
    additions = bucket(plans.certificates, np.maximum(start, plans.known_on.to_numpy()))
    removals = bucket(plans.certificates, planned)
    base = (actual + additions - removals).cumsum()
    return base, prior


def rebuild(queries, actual, plans, updates):
    for rows, forecast in updates:
        yield vectorized(rows, None, forecast)


def incremental(queries, actual, plans, updates):
    base, prior = daily_totals(actual, plans)
    for rows, forecast in updates:
        more_base, more_prior = daily_totals(rows, forecast)
        base += more_base
        prior += more_prior
        yield np.where(prior > 50_000, (base + 1) // 2, 0).tolist()


def vectorized(records, opening, plans):
    if plans is None:
        daily = records.groupby("date", sort=False)[["mass_kg", "certificates"]].sum()
        totals = daily.reindex(CALENDAR, fill_value=0).cumsum()
        prior = totals.mass_kg.shift(1, fill_value=0).to_numpy()[opening]
        base = totals.certificates.to_numpy()
    else:
        base, prior = daily_totals(records, plans)
    return np.where(prior > 50_000, (base + 1) // 2, 0).tolist()


def loop(records, opening, plans):
    """One pass over pandas tuples, then a cumulative scan over the 365 days."""
    base = [0] * 366
    prior = [0] * 366
    ends = {0: 90, 90: 181, 181: 273, 273: 365}
    if plans is None:
        for date, kg, count in records.itertuples(index=False, name=None):
            day = date.dayofyear - 1
            base[day] += count
            prior[ends[opening[day]]] += kg
    else:
        for date, kg, count, known in records.itertuples(index=False, name=None):
            day = date.dayofyear - 1
            visible = known.dayofyear - 1 if known.year == 2027 else 365
            base[max(day, visible)] += count
            prior[max(ends[opening[day]], visible)] += kg
        for date, _, count, known in plans.itertuples(index=False, name=None):
            day = date.dayofyear - 1
            visible = known.dayofyear - 1 if known.year == 2027 else 0
            base[max(opening[day], visible)] += count
            base[day] -= count
    result = []
    kg = count = 0
    for i in range(365):
        kg += prior[i]
        count += base[i]
        result.append((count + 1) // 2 if kg > 50_000 else 0)
    return result
