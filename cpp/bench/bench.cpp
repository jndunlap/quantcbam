// How long each call takes: the C++ wrapper against the raw C call, and how the price scales
// with the length of the auction history. Build optimised and run:
//   scripts/check-cpp.sh --bench
// Times are the median of several rounds, per call, on this machine; they are not a promise.
#include "quant_cbam.hpp"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <vector>

namespace qc = quant_cbam;
using Clock = std::chrono::steady_clock;

static volatile std::int64_t sink;

template <class F>
static double ns_per_call(F f, int calls) {
    std::vector<double> rounds;
    for (int r = 0; r < 7; ++r) {
        auto t0 = Clock::now();
        for (int i = 0; i < calls; ++i) f(i);
        auto t1 = Clock::now();
        rounds.push_back(std::chrono::duration<double, std::nano>(t1 - t0).count() / calls);
    }
    std::sort(rounds.begin(), rounds.end());
    return rounds[rounds.size() / 2];
}

static void row(const char *what, double ns) {
    if (ns >= 1e6) std::printf("  %-58s %9.2f ms\n", what, ns / 1e6);
    else if (ns >= 1e3) std::printf("  %-58s %9.2f us\n", what, ns / 1e3);
    else std::printf("  %-58s %9.0f ns\n", what, ns);
}

// Weekdays from 2026-01-05 for `weeks` weeks, one auction a day at a slowly rising price.
static std::vector<qc::Auction> history(int weeks) {
    std::vector<qc::Auction> out;
    std::chrono::sys_days day = std::chrono::year{2026} / 1 / 5;
    for (int w = 0; w < weeks; ++w) {
        for (int d = 0; d < 5; ++d) {
            std::chrono::year_month_day ymd{day + std::chrono::days{7 * w + d}};
            out.push_back({qc::Date(ymd), qc::Eur::from_cents(7000 + w * 10 + d), 1000});
        }
    }
    return out;
}

int main() {
    std::printf("quant_cbam %s, per call (median of 7 rounds)\n\n", qc::engine_version().c_str());

    // Two years of auctions: a backtest's history. Priced on a day near its end.
    auto rows = history(104);
    qc::AuctionHistory prepared(rows);
    qc::Date late{2027, 12, 15};
    std::printf("price_in_force, %zu auctions:\n", rows.size());
    row("C++, prepared AuctionHistory", ns_per_call([&](int) { sink = qc::price_in_force(prepared, late).value.cents(); }, 300));
    row("C++, from std::vector<Auction> (converts every call)",
        ns_per_call([&](int) { sink = qc::price_in_force(rows, late).value.cents(); }, 300));
    row("raw C ets_price_in_force", ns_per_call([&](int) {
            ets_certificate_price p{};
            ets_price_in_force(prepared.data(), prepared.size(), late.ymd(), nullptr, 0, nullptr, 0, &p);
            sink = p.value_micros;
        }, 300));

    std::printf("\nprice_in_force by history length (prepared):\n");
    for (int weeks : {4, 13, 52, 104, 260}) {
        auto h = history(weeks);
        qc::AuctionHistory ph(h);
        std::chrono::year_month_day last{std::chrono::sys_days(std::chrono::year{2026} / 1 / 5) + std::chrono::days{7 * weeks + 1}};
        qc::Date day(last);
        if (day.ymd() < 20270105) day = qc::Date{2027, 1, 6};
        if (h.back().date.ymd() < 20261228) continue;  // the price needs auctions up to the last week
        char label[64];
        std::snprintf(label, sizeof label, "%d weeks, %zu auctions", weeks, h.size());
        row(label, ns_per_call([&](int) { sink = qc::price_in_force(ph, day).value.cents(); }, 200));
    }

    std::printf("\nbatch: 357 consecutive days in 2027 priced from the same %zu auctions:\n", rows.size());
    std::vector<ets_query> queries;
    std::chrono::sys_days d0 = std::chrono::year{2027} / 1 / 6;
    for (int n = 0; n < 357; ++n) {
        std::chrono::year_month_day ymd{d0 + std::chrono::days{n}};
        ets_query q{};
        q.kind = 1;
        q.as_of = qc::Date(ymd).ymd();
        queries.push_back(q);
    }
    std::vector<std::int64_t> cents;
    for (const auto &q : queries)
        cents.push_back(qc::price_in_force(prepared, qc::Date::from_ymd(q.as_of)).value.cents());
    const auto check = qc::batch(queries, {}, prepared);
    if (check.size() != cents.size()) return 1;
    for (std::size_t i = 0; i < check.size(); ++i)
        if (check[i].price.value_micros != cents[i] * 10000) return 1;
    double one_by_one = ns_per_call([&](int) {
        for (const auto &q : queries)
            sink = qc::price_in_force(prepared, qc::Date::from_ymd(q.as_of)).value.cents();
    }, 3);
    row("357 price_in_force calls", one_by_one);
    char label[64];
    std::snprintf(label, sizeof label, "one qc::batch of the %zu days with a price", queries.size());
    row(label, ns_per_call([&](int) { sink = qc::batch(queries, {}, prepared).back().price.value_micros / 10000; }, 3));

    std::printf("\nthe obligation functions, 250 imports:\n");
    qc::Obligation obligation;
    for (int i = 0; i < 250; ++i)
        obligation.push_back({qc::Date{2027, 1 + i % 12, 1 + i % 28}, 1000 + i, 10 + i % 7});
    row("required_holding", ns_per_call([&](int) { sink = qc::required_holding(obligation, qc::Date{2027, 7, 1}); }, 2000));
    row("surrender_due", ns_per_call([&](int) { sink = qc::surrender_due(obligation, 2027).certificates; }, 2000));
    row("repurchase_cap", ns_per_call([&](int) { sink = qc::repurchase_cap(obligation, 2027, 2000, 0, qc::Date{2028, 10, 15}); }, 2000));
    row("holding_split", ns_per_call([&](int) { sink = qc::holding_split(obligation, 2027, 2000, qc::Date{2027, 3, 1}).at_risk; }, 2000));
    row("last_week_of_quarter", ns_per_call([&](int) { sink = qc::last_week_of_quarter(qc::Date{2027, 12, 24}); }, 20000));

    std::printf("\nholding on every day of 2027 (365 days):\n");
    std::vector<qc::Date> year_days;
    for (std::int32_t d = qc::Date{2027, 1, 1}.days(); d <= qc::Date{2027, 12, 31}.days(); ++d)
        year_days.push_back(qc::Date::from_days(d));
    row("365 required_holding calls, 250 imports", ns_per_call([&](int) {
            for (const auto &d : year_days) sink = qc::required_holding(obligation, d);
        }, 3));
    std::vector<qc::Import> imports;
    for (int i = 0; i < 250; ++i) imports.push_back({qc::Date{2027, 1 + i % 12, 1 + i % 28}, 1000 + i, 10 + i % 7});
    row("one qc::holding, 250 imports", ns_per_call([&](int) { sink = qc::holding(imports, year_days).back(); }, 20));
    for (std::size_t n : {std::size_t(100'000), std::size_t(1'000'000)}) {
        std::vector<std::int32_t> date(n), known(n);
        std::vector<std::int64_t> mass(n, 1000), certificates(n, 10);
        for (std::size_t i = 0; i < n; ++i) {
            date[i] = qc::Date{2027, 1, 1}.days() + static_cast<std::int32_t>(i % 365);
            known[i] = date[i] + static_cast<std::int32_t>(i % 30);
        }
        std::vector<std::int32_t> q;
        for (const auto &d : year_days) q.push_back(d.days());
        char label[64];
        std::snprintf(label, sizeof label, "qc::holding_columns, %zu imports read in place", n);
        row(label, ns_per_call([&](int) {
                sink = qc::holding_columns({date.data(), known.data(), mass.data(), certificates.data(), n}, {}, q).back().quantity;
            }, 5));
        if (n == 1'000'000) {
            const qc::HoldingColumns source{date.data(), nullptr, mass.data(), certificates.data(), n};
            auto delta = source;
            delta.size = 1000;
            const auto book = qc::Prepared::from_columns(source);
            if (book.holding(year_days) != book.holding_array(q) || book.holding(year_days.back()) != 5'000'000 ||
                book.append_columns(delta).holding(year_days.back()) != 5'005'000) return 1;
            std::printf("\nPrepared holdings, 1,000,000 actuals:\n");
            row("Prepare and read one day", ns_per_call([&](int) {
                sink = qc::Prepared::from_columns(source).holding(year_days.back());
            }, 12));
            row("One date", ns_per_call([&](int) { sink = book.holding(year_days.back()); }, 10000));
            row("365 dates", ns_per_call([&](int) { sink = book.holding(year_days).back(); }, 500));
            row("365 Date32 values", ns_per_call([&](int) { sink = book.holding_array(q).back(); }, 500));
            row("Append 1,000 and read one day", ns_per_call([&](int) {
                sink = book.append_columns(delta).holding(year_days.back());
            }, 200));
        }
    }

    std::printf("\nrefusals (an exception thrown and caught):\n");
    row("price_in_force with no auctions (MissingFixing)", ns_per_call([&](int) {
            try { (void)qc::price_in_force(qc::AuctionHistory(), late); } catch (const qc::MissingFixing &e) { sink = e.code(); }
        }, 2000));
    return 0;
}
