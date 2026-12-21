// Tests of quant_cbam.hpp against the library. No framework: each CHECK prints the line that
// failed, and main returns the number of failures. The expected values are the Python tests'
// (python/tests/test_quant_cbam.py), so both interfaces give the same answers.
#include "quant_cbam.hpp"

#include <cstdio>
#include <functional>
#include <iostream>
#include <string>
#include <thread>
#include <vector>

namespace qc = quant_cbam;
using qc::Auction;
using qc::Date;
using qc::Eur;
using qc::Import;

static int failures = 0;

#define CHECK(cond)                                                      \
    do {                                                                 \
        if (!(cond)) {                                                   \
            std::fprintf(stderr, "%s:%d: CHECK(%s)\n", __FILE__, __LINE__, #cond); \
            ++failures;                                                  \
        }                                                                \
    } while (0)

#define CHECK_EQ(a, b)                                                                        \
    do {                                                                                      \
        auto va_ = (a);                                                                       \
        auto vb_ = (b);                                                                       \
        if (!(va_ == vb_)) {                                                                  \
            std::cerr << __FILE__ << ":" << __LINE__ << ": " #a " == " #b ": got " << va_ << " vs " << vb_ << "\n"; \
            ++failures;                                                                       \
        }                                                                                     \
    } while (0)

// Runs f, which must throw E; returns the exception for more checks.
template <class E, class F>
static std::optional<E> throws(F f, int line) {
    try {
        f();
    } catch (const E &e) {
        return e;
    } catch (const std::exception &e) {
        std::fprintf(stderr, "%s:%d: wrong exception: %s\n", __FILE__, line, e.what());
        ++failures;
        return std::nullopt;
    }
    std::fprintf(stderr, "%s:%d: nothing thrown\n", __FILE__, line);
    ++failures;
    return std::nullopt;
}
#define THROWS(E, expr) throws<E>([&] { (void)(expr); }, __LINE__)

static bool contains(const std::string &s, const std::string &part) { return s.find(part) != std::string::npos; }

static Date D(const char *s) { return Date::parse(s); }
static Eur E(const char *s) { return Eur::parse(s); }

static const std::vector<Auction> two_weeks = {{D("2027-01-12"), E("80.00"), 1000}, {D("2027-01-19"), E("83.00"), 1000}};

static void observed_fixings() {
    const Auction rows[] = {{D("2027-04-06"), E("80"), 1000}, {D("2027-04-08"), E("84"), 3000}};
    const qc::Published release{"2027-W14", E("83.05"), D("2027-04-12")};
    auto running = qc::fixing(rows, "2027-W14", D("2027-04-07"), true, {release});
    CHECK_EQ(running.value_micros, 80000000);
    CHECK_EQ(running.status, qc::FixingStatus::partial);
    CHECK(!running.complete && !running.difference_cents());
    auto final = qc::fixing(rows, "2027-04-07", D("2027-04-12"), false, {release});
    CHECK_EQ(final.period, "2027-W14");
    CHECK_EQ(final.status, qc::FixingStatus::published);
    CHECK(final.complete && final.computed_cents == 8300 && final.published_cents == 8305);
    CHECK(final.difference_cents() == 5);
    CHECK_EQ(final.value_micros, 83050000);
    auto carried = qc::fixing(rows, "2027-W15", D("2027-04-18"));
    CHECK_EQ(carried.status, qc::FixingStatus::carried);
    CHECK(carried.carried_from == "2027-W14");
    auto only = qc::fixing({}, "2027-W14", release.published_on, false, {release});
    CHECK(!only.computed_cents && !only.difference_cents());
    const Auction jan[] = {{D("2027-01-04"), E("90"), 1}, {D("2027-01-05"), E("90.01"), 1},
                           {D("2027-01-11"), E("80"), 200}};
    auto cutoff = D("2027-04-04");
    CHECK_EQ(qc::fixing(jan, "2027-01", cutoff).value_micros, 82502500);
    CHECK_EQ(qc::fixing(jan, "2027Q1", cutoff).value_micros, 80770000);
    CHECK_EQ(qc::fixing(jan, "2027-01", cutoff, false, {}, qc::FixingIndex::auction).value_micros, 80099100);
    CHECK(THROWS(qc::MissingFixing, qc::fixing(rows, "2027-W14", D("2027-04-07"))));
    CHECK(THROWS(qc::InvalidInput, qc::fixing(rows, "2027-W14", cutoff, false, {release}, qc::FixingIndex::auction)));
    CHECK(THROWS(qc::InvalidInput, qc::fixing(rows, std::string(16, 'a'), cutoff)));
    CHECK(THROWS(qc::InvalidInput, qc::fixing(rows, std::string("2027\0Q1", 7), cutoff)));
    auto bad = THROWS(qc::InvalidInput, qc::fixing(rows, "2027-W14", cutoff, false, {release, release}));
    CHECK(bad && bad->detail("table") == "published" && bad->detail("row") == "1");
    CHECK(THROWS(qc::InvalidInput, qc::fixing(rows, "2027-W14", cutoff, false, {{"2027-W14", E("0"), cutoff}})));
}

static void values() {
    CHECK_EQ(E("83").cents(), 8300);
    CHECK_EQ(E("83.5").cents(), 8350);
    CHECK_EQ(E(" 83.50 ").cents(), 8350);
    CHECK_EQ(E("0.07").cents(), 7);
    CHECK_EQ(E("83.500").cents(), 8350);
    CHECK_EQ(E(".5").cents(), 50);
    CHECK_EQ(E("83.00").str(), std::string("83.00"));
    CHECK_EQ(Eur::from_cents(-150).str(), std::string("-1.50"));
    for (const char *bad : {"", "8e1", "83.001", "-1", "1,00", "abc", ".", "99999999999999999999"})
        CHECK(THROWS(qc::InvalidInput, Eur::parse(bad)));
    CHECK_EQ(D("2027-04-14").ymd(), 20270414);
    CHECK_EQ(Date::from_ymd(20240229), (Date{2024, 2, 29}));
    CHECK(D("2027-04-14") < D("2027-04-15"));
    CHECK_EQ(D("2027-04-14").str(), std::string("2027-04-14"));
    for (const char *bad : {"2027-4-14", "2027-02-30", "20270414", "2027-04-14x", "0999-01-01"})
        CHECK(THROWS(qc::InvalidInput, Date::parse(bad)));
    auto f = qc::Error::parse_flat_json(R"({"code":1,"kind":"InvalidInput","message":"a \"b\" \u00e9\n","row":3})");
    CHECK_EQ(f["message"], std::string("a \"b\" \xC3\xA9\n"));
    CHECK_EQ(f["row"], std::string("3"));
    CHECK(qc::engine_version().size() > 0);
}

static void review_fixes() {
    // 1. Day numbers never overflow: every int32 maps to a day and back where the day is valid.
    for (std::int32_t n : {INT32_MIN, INT32_MIN + 1, -1, 0, 1, INT32_MAX - 1, INT32_MAX}) {
        Date d = Date::from_days(n);
        CHECK(!d.valid() || d.days() == n);
    }
    CHECK_EQ((Date{2000000000, 1, 1}.days()), INT32_MAX);
    CHECK_EQ((Date{-2000000000, 1, 1}.days()), INT32_MIN);

    // 2. A bad date is refused as a date, before the engine, naming the argument or the row.
    auto e1 = THROWS(qc::InvalidInput, qc::required_holding(std::vector<Import>{}, Date{2027, 13, 1}));
    if (e1) {
        CHECK(contains(e1->what(), "as_of must be a real day from 1000-01-01 to 9999-12-31; got 2027-13-01"));
        CHECK(!contains(e1->what(), "YYYYMMDD"));
    }
    auto e2 = THROWS(qc::InvalidInput, qc::required_holding(std::vector<Import>{}, Date{12027, 1, 1}));
    if (e2) CHECK(contains(e2->what(), "got 12027-01-01"));
    auto e3 = THROWS(qc::InvalidInput, qc::last_week_of_quarter(D("2027-12-24"), {D("2027-12-31"), Date{2027, 2, 29}}));
    if (e3) {
        CHECK_EQ(e3->table().value_or(""), std::string("holidays"));
        CHECK_EQ(e3->row().value_or(-1), 1);
        CHECK(contains(e3->what(), "got 2027-02-29"));
    }
    auto e4 = THROWS(qc::InvalidInput, qc::surrender_due({{D("2027-02-01"), 1, 1}, {Date{2027, 4, 31}, 1, 1}}, 2027));
    if (e4) {
        CHECK_EQ(e4->table().value_or(""), std::string("imports"));
        CHECK_EQ(e4->row().value_or(-1), 1);
        CHECK_EQ(e4->column().value_or(""), std::string("date"));
    }
    auto e5 = THROWS(qc::InvalidInput, qc::holding_split({{D("2027-02-01"), 60'000, 10}}, 2027, 5, Date{2027, 0, 1}));
    if (e5) CHECK(contains(e5->what(), "bought must be a real day"));
    auto e6 = THROWS(qc::InvalidInput,
                     qc::price_in_force(two_weeks, D("2027-01-26"), qc::Calendar{{}, std::vector<Date>{Date{}}}));
    if (e6) CHECK_EQ(e6->table().value_or(""), std::string("no_auction_weeks"));

    // 3. Eur arithmetic is exact and refuses to wrap.
    CHECK_EQ(E("83.00") * 61, E("5063.00"));
    CHECK_EQ(61 * E("83.00"), E("5063.00"));
    CHECK_EQ(E("80.10") + E("0.95") - E("1.05"), E("80.00"));
    CHECK_EQ(-E("1.50"), Eur::from_cents(-150));
    Eur total;
    total += E("10.00");
    total *= 3;
    total -= E("0.01");
    CHECK_EQ(total.str(), std::string("29.99"));
    const Eur max = Eur::from_cents(INT64_MAX), min = Eur::from_cents(INT64_MIN);
    CHECK(THROWS(std::overflow_error, max + Eur::from_cents(1)));
    CHECK(THROWS(std::overflow_error, min - Eur::from_cents(1)));
    CHECK(THROWS(std::overflow_error, -min));
    CHECK(THROWS(std::overflow_error, max * 2));
    CHECK(THROWS(std::overflow_error, min * -1));
    CHECK(THROWS(std::overflow_error, Eur::from_cents(-2) * (INT64_MAX / 2 + 2)));
    CHECK_EQ(min * 1, min);
    CHECK_EQ(max * -1, Eur::from_cents(-INT64_MAX));
    CHECK_EQ(Eur::from_cents(0) * INT64_MIN, Eur::from_cents(0));
}

static void timing() {
    const auto friday = D("2027-04-16");
    const auto monday = D("2027-04-19");
    const auto tuesday = D("2027-04-20");
    const auto wednesday = D("2027-04-21");
    CHECK(qc::order_valid(friday, monday));
    CHECK(!qc::order_valid(friday, tuesday));
    CHECK_EQ(qc::working_day(friday, 2), tuesday);
    CHECK_EQ(qc::working_day(friday, 2, {tuesday}), wednesday);
    CHECK_EQ(qc::working_day(tuesday, 0, {tuesday}), tuesday);
    CHECK(!qc::order_valid(friday, tuesday, {tuesday}));
    const auto decision = qc::order_valid(friday, wednesday, {tuesday}, qc::explain);
    CHECK(!decision.order_valid && decision.rule == "C(2026) 8367 Article 13(1)");
    THROWS(qc::InvalidInput, qc::order_valid(tuesday, monday));
    CHECK_EQ(qc::working_day(monday, -1), friday);
    THROWS(qc::InvalidInput, qc::last_week(monday, -1));
    CHECK(qc::last_week(D("2027-03-23"), 2));
    CHECK(!qc::last_week_of_quarter(D("2027-03-30"), {}, 2));
    // A held-back order (R-26): Monday 29th's order waits for Tuesday's quote and clears too late; 22nd is last.
    CHECK(!qc::last_week(D("2027-03-29"), 2));
    CHECK(qc::last_week(D("2027-03-22"), 2));
    const qc::Calendar closed{{tuesday}, std::nullopt};
    const qc::AuctionHistory history({{D("2027-04-06"), E("80.00"), 1000}});
    const auto book = qc::prepare({}, {}, history, closed);
    CHECK_EQ(book.price(friday).next_change, wednesday);
    CHECK_EQ(qc::price_in_force(history, friday).next_change, tuesday);
    CHECK_EQ(book.working_day(friday, 2), wednesday);
    CHECK(book.order_valid(friday, monday));
    CHECK(!book.order_valid(friday, wednesday, qc::explain).order_valid);
    CHECK(book.last_week(D("2027-03-23"), 2));
    CHECK((book.last_week_array({D("2027-03-23"), D("2027-03-30")}, 2) == std::vector<std::uint8_t>{1, 0}));
}

static void price() {
    const qc::AuctionHistory history_2013({{D("2013-01-08"), E("10.00"), 1}, {D("2013-01-10"), E("12.00"), 3}});
    const auto first = D("2013-01-15");
    qc::Calendar replay{};
    replay.as_if = true;
    THROWS(qc::MissingFixing, qc::price_in_force(history_2013, first));
    THROWS(qc::MissingFixing, qc::price_in_force(history_2013, D("2013-01-14"), replay));
    const auto historical = qc::price_in_force(history_2013, first, replay);
    CHECK_EQ(historical.value, E("11.50"));
    CHECK(historical.mode == "as_if" && historical.on_sale_from == first);
    const auto past = qc::prepare({}, {}, history_2013, replay).append({});
    CHECK_EQ(past.price(first).value, historical.value);
    CHECK(past.price(first).mode == "as_if");
    CHECK_EQ(past.price_array({first}).at(0), 1150);
    const auto mixed = past.price_rows({D("2013-01-14"), first});
    CHECK(!mixed[0] && mixed[1] && mixed[1].value() == 1150);
    const ets_query request{1, 20130115, 0, 0, 0, 0, -1};
    CHECK(qc::batch_rows({request}, {}, history_2013, replay).at(0).value().price.value_micros == 11500000);
    CHECK(past.order_valid(first, D("2013-01-21"), qc::explain).mode == "as_if");
    CHECK(qc::order_valid(first, D("2013-01-21"), {}, true));
    CHECK(!past.order_valid(first, D("2013-01-22")));
    THROWS(qc::MissingAuction, past.price(D("2013-01-22")));

    // The Python docstring: two auctions in W14, priced on 14 April 2027.
    auto p = qc::price_in_force({{D("2027-04-06"), E("80.00"), 1000}, {D("2027-04-08"), E("84.00"), 3000}},
                                D("2027-04-14"));
    CHECK_EQ(p.value, E("83.00"));
    CHECK_EQ(p.status, qc::PriceStatus::computed);
    CHECK_EQ(p.week, std::string("2027-W14"));
    CHECK_EQ(p.source_week, std::string("2027-W14"));
    CHECK_EQ(p.published_on, D("2027-04-12"));
    CHECK(p.on_sale_from == D("2027-04-13"));
    CHECK(p.on_sale_until == D("2027-04-19"));

    p = qc::price_in_force(two_weeks, D("2027-01-26"));
    CHECK_EQ(p.value.str(), std::string("83.00"));
    CHECK_EQ(p.week, std::string("2027-W03"));
    CHECK_EQ(p.week_start, D("2027-01-18"));
    CHECK(p.on_sale_from == D("2027-02-01"));
    CHECK(p.on_sale_until == p.on_sale_from);
    const auto expired = qc::price_in_force(two_weeks, D("2027-01-25"));
    CHECK(!expired.on_sale_from && !expired.on_sale_until);
    CHECK_EQ(qc::price_in_force(two_weeks, D("2027-01-25")).week, std::string("2027-W02"));
    CHECK_EQ(qc::price_in_force(two_weeks, D("2027-01-31")).week, std::string("2027-W03"));

    // A Monday holiday keeps the old price a day longer.
    qc::Calendar holiday{{D("2027-01-25")}, std::nullopt};
    p = qc::price_in_force(two_weeks, D("2027-01-26"), holiday);
    CHECK_EQ(p.value, E("80.00"));
    CHECK_EQ(p.week, std::string("2027-W02"));

    // Volume weighted, same-day auctions told apart by label.
    std::vector<Auction> same_day = {{D("2027-01-12"), E("80.00"), 1000, "EU"}, {D("2027-01-12"), E("84.00"), 3000, "DE"}};
    CHECK_EQ(qc::price_in_force(same_day, D("2027-01-19")).value, E("83.00"));

    // No look-ahead, and an auction not held yet is ignored.
    auto later = two_weeks;
    later.push_back({D("2027-01-26"), E("99.00"), 1000});
    CHECK_EQ(qc::price_in_force(later, D("2027-01-26")).value, E("83.00"));
    for (const char *day : {"2027-01-26", "2027-01-27"}) {
        auto rows = two_weeks;
        rows.push_back({D(day), std::nullopt, 1000});
        CHECK_EQ(qc::price_in_force(rows, D("2027-01-26")).value, E("83.00"));
    }

    // A week without auctions carries the last.
    p = qc::price_in_force({{D("2027-12-16"), E("90.00"), 1000}}, D("2028-01-05"));
    CHECK_EQ(p.value, E("90.00"));
    CHECK_EQ(p.week, std::string("2027-W52"));
    CHECK_EQ(p.week_start, D("2027-12-27"));
    CHECK_EQ(p.published_on, D("2028-01-03"));
    CHECK(p.on_sale_from == D("2028-01-04"));
    CHECK(p.on_sale_until == D("2028-01-10"));
    CHECK_EQ(p.status, qc::PriceStatus::carried);

    // A prepared history prices many days, as a backtest does: one +1 EUR week after another.
    qc::AuctionHistory history;
    Date start{2027, 3, 29};
    int i = 0;
    for (int n = 0; n < 28; ++n) {
        if (n % 7 >= 5) continue;
        int day = start.day + n;
        Date d = day <= 31 ? Date{2027, 3, day} : Date{2027, 4, day - 31};
        history.push_back({d, Eur::from_cents((70 + i / 5) * 100), 1000});
        ++i;
    }
    CHECK_EQ(qc::price_in_force(history, D("2027-04-07")).value, E("70.00"));
    CHECK_EQ(qc::price_in_force(history, D("2027-04-14")).value, E("71.00"));
    CHECK_EQ(qc::price_in_force(history, D("2027-04-21")).value, E("72.00"));
}

static void price_errors() {
    auto e1 = THROWS(qc::MissingFixing, qc::price_in_force({{D("2026-12-29"), E("80.00"), 1000}}, D("2027-01-04")));
    if (e1) {
        CHECK(contains(e1->what(), "goes on sale on 2027-01-05. No auction can give"));
        CHECK_EQ(e1->reason().value_or(""), std::string("before_weekly_pricing"));
        CHECK_EQ(e1->code(), 3);
        CHECK_EQ(e1->kind(), std::string("MissingFixing"));
    }
    auto e2 = THROWS(qc::MissingFixing, qc::price_in_force(std::vector<Auction>{}, D("2027-04-07")));
    if (e2) {
        CHECK(contains(e2->what(), "No CBAM certificate price is on sale on 2027-04-07"));
        CHECK(contains(e2->what(), "Pass the auctions from 2027-03-22 (a Monday) up to 2027-04-07."));
    }
    std::vector<Auction> to_new_year = {{D("2027-12-07"), E("80.00"), 1000}, {D("2027-12-14"), E("80.00"), 1000}};
    qc::Calendar christmas;
    for (int d = 24; d <= 31; ++d) christmas.holidays.push_back({2027, 12, d});
    christmas.holidays.push_back({2028, 1, 1});
    auto e3 = THROWS(qc::MissingFixing, qc::price_in_force(to_new_year, D("2028-01-03"), christmas));
    if (e3) CHECK_EQ(e3->reason().value_or(""), std::string("holidays"));

    auto e4 = THROWS(qc::MissingFixing,
                     qc::price_in_force({{D("2027-03-23"), E("80.00"), 1000}, {D("2027-03-30"), E("80.00"), 1000}},
                                        D("2027-03-30"), qc::Calendar{{D("2027-03-26"), D("2027-03-29")}, std::nullopt}));
    if (e4) CHECK_EQ(e4->reason().value_or(""), std::string("auctions_missing"));

    // A missing week is named in detail, and the hint speaks C++.
    auto e5 = THROWS(qc::MissingAuction, qc::price_in_force({{D("2027-03-02"), E("70.00"), 1000}}, D("2027-03-23")));
    if (e5) {
        CHECK_EQ(e5->detail("week").value_or(""), std::string("2027-W11"));
        CHECK_EQ(e5->detail("week_start").value_or(""), std::string("2027-03-15"));
        CHECK(contains(e5->what(), "In C++:"));
        CHECK_EQ(e5->detail("message").value_or(""), std::string(e5->what()));
    }

    // A past auction without a price is named by row and this header's column.
    std::vector<Auction> rows = {{D("2027-01-26"), std::nullopt, 1000}, two_weeks[0], two_weeks[1],
                                 {D("2027-01-21"), std::nullopt, 1000}};
    auto e6 = THROWS(qc::MissingAuction, qc::price_in_force(rows, D("2027-01-26")));
    if (e6) {
        CHECK_EQ(e6->row().value_or(-1), 3);
        CHECK_EQ(e6->column().value_or(""), std::string("clearing_price"));
        CHECK(std::string(e6->what()).rfind("auctions row 3 (2027-01-21) has no clearing price", 0) == 0);
        CHECK(contains(e6->what(), "set cancelled = true"));
    }

    // Bad rows are refused before the engine, naming the table, row and column.
    struct Bad { Auction a; const char *column; };
    std::vector<Bad> bad = {
        {{D("2027-01-12"), Eur::from_cents(0), 1000}, "clearing_price"},
        {{D("2027-01-12"), E("80.00"), 1000, "EU", true}, "clearing_price"},
        {{D("2027-01-12"), E("80.00"), 1000, ""}, "auction"},
        {{D("2027-01-12"), E("80.00"), 1000, std::string("EU\0X", 4)}, "auction"},
        {{D("2027-01-12"), E("80.00"), 0}, "volume"},
        {{Date{2027, 2, 30}, E("80.00"), 1000}, "date"},
    };
    for (const auto &b : bad) {
        auto e = THROWS(qc::InvalidInput, qc::price_in_force({two_weeks[0], b.a}, D("2027-01-26")));
        if (e) {
            CHECK_EQ(e->table().value_or(""), std::string("auctions"));
            CHECK_EQ(e->row().value_or(-1), 1);
            CHECK_EQ(e->column().value_or(""), std::string(b.column));
            CHECK_EQ(e->kind(), std::string("InvalidInput"));
        }
    }
    auto dup = THROWS(qc::InvalidInput,
                      qc::price_in_force({{D("2027-01-12"), E("80.00"), 1000}, {D("2027-01-12"), E("81.00"), 1000}},
                                         D("2027-01-19")));
    if (dup) CHECK(contains(dup->what(), "auction label"));
    if (dup) CHECK(contains(dup->what(), "labelled \"EU\""));
    {
        const std::string a = "Auction 4. Period CAP3 EU", b = "EU (TCAP)";
        std::vector<qc::Auction> week{{D("2027-01-12"), E("80.00"), 1000, a}, {D("2027-01-12"), E("82.00"), 3000, b}};
        CHECK_EQ(qc::price_in_force(week, D("2027-01-19")).value.cents(), 8150);
        week.push_back({D("2027-01-12"), E("81.00"), 1000, a});
        auto same = THROWS(qc::InvalidInput, qc::price_in_force(week, D("2027-01-19")));
        if (same) CHECK(contains(same->what(), "\"" + a + "\""));
        if (same) CHECK(!contains(same->what(), "\"~"));
    }

    CHECK(THROWS(qc::InvalidInput, qc::price_in_force(two_weeks, Date{2027, 13, 1})));
    auto late = THROWS(qc::InvalidInput, qc::price_in_force(two_weeks, D("9999-01-04")));
    if (late) CHECK(std::string(late->what()).rfind("as_of 9999-01-04 is after 9998", 0) == 0);
    auto hol = THROWS(qc::InvalidInput, qc::price_in_force(two_weeks, D("2027-01-26"), {{Date{2027, 1, 32}}, std::nullopt}));
    if (hol) CHECK_EQ(hol->table().value_or(""), std::string("holidays"));
    // Every exception is a qc::Error and a std::exception.
    CHECK(THROWS(qc::InputError, qc::price_in_force(two_weeks, Date{})));
    CHECK(THROWS(qc::Error, qc::price_in_force(two_weeks, Date{})));
    CHECK(THROWS(std::runtime_error, qc::price_in_force(two_weeks, Date{})));
}

static void holding() {
    qc::Obligation obligation({{D("2027-02-01"), 60'000, 101}, {D("2027-05-01"), 10'000, 20}});
    CHECK_EQ(qc::required_holding(obligation, D("2027-03-15")), 0);
    CHECK_EQ(qc::required_holding(obligation, D("2027-05-02")), 61);
    CHECK_EQ(qc::required_holding(obligation, D("2027-04-01")), 61);
    CHECK_EQ(qc::required_holding(obligation, D("2028-01-10")), 0);
    CHECK_EQ(qc::required_holding(qc::Obligation(), D("2027-05-02")), 0);
    CHECK_EQ(qc::required_holding(std::vector<Import>{}, D("2027-05-02")), 0);
    CHECK_EQ(qc::required_holding({{D("2027-01-15"), 80'000, 4'000}}, D("2027-04-07")), 2000);
    auto at = [](std::vector<Import> m, const char *day) { return qc::required_holding(m, D(day)); };
    CHECK_EQ(at({{D("2027-03-31"), 60'000, 100}}, "2027-03-31"), 0);
    CHECK_EQ(at({{D("2027-03-31"), 60'000, 100}}, "2027-04-01"), 50);
    CHECK_EQ(at({{D("2027-01-05"), 50'000, 100}}, "2027-12-31"), 0);  // exactly 50,000 kg is not liable

    auto e = THROWS(qc::InvalidInput, qc::required_holding({{D("2027-02-01"), 1, 1}, {D("2027-02-01"), -5, 1}}, D("2027-05-02")));
    if (e) {
        CHECK_EQ(e->table().value_or(""), std::string("imports"));
        CHECK_EQ(e->row().value_or(-1), 1);
        CHECK_EQ(e->column().value_or(""), std::string("mass_kg"));
    }
    CHECK(THROWS(qc::InvalidInput, qc::required_holding(obligation, Date{2027, 2, 29})));
}

static void last_week() {
    CHECK(!qc::last_week_of_quarter(D("2027-12-24")));
    CHECK(qc::last_week_of_quarter(D("2027-12-24"), {D("2027-12-31")}));
    CHECK(qc::last_week_of_quarter(D("2027-12-28")));
    CHECK(!qc::last_week_of_quarter(D("2026-12-28")));
    std::vector<Date> none;
    CHECK(qc::last_week_of_quarter(D("2027-03-31"), none));
}

static void obligation() {
    std::vector<Import> imports = {{D("2027-02-01"), 60'000, 101}};
    auto due = qc::surrender_due(imports, 2027);
    CHECK_EQ(due.certificates, 101);
    CHECK_EQ(due.deadline, D("2028-09-30"));
    CHECK(due.liable);
    CHECK(!due.declared);
    auto declared = qc::surrender_due(imports, 2027, 12);
    CHECK_EQ(declared.certificates, 12);
    CHECK(declared.declared);
    auto none = qc::surrender_due(imports, 2026);
    CHECK_EQ(none.certificates, 0);
    CHECK_EQ(none.deadline, D("2027-09-30"));
    CHECK(!qc::surrender_due(std::vector<Import>{}, 2028).liable);
    CHECK(THROWS(qc::InvalidInput, qc::surrender_due(imports, 2027, -2)));
    CHECK(THROWS(qc::InvalidInput, qc::surrender_due(imports, 2025)));

    CHECK_EQ(qc::repurchase_cap(imports, 2027, 80, 0, D("2028-10-15")), 51);
    std::vector<Import> liable = {{D("2027-02-01"), 60'000, 10}};
    CHECK_EQ(qc::repurchase_cap(liable, 2027, 10, 0, D("2027-10-15")), 5);
    CHECK_EQ(qc::repurchase_cap(liable, 2027, 10, 2, D("2028-10-15")), 3);
    CHECK_EQ(qc::repurchase_cap(liable, 2027, 4, 2, D("2028-10-15")), 2);
    CHECK(THROWS(qc::InvalidInput, qc::repurchase_cap(liable, 2027, -1, 0, D("2028-10-15"))));

    THROWS(qc::InvalidInput, qc::holding_split(liable, 2027, 18, D("2027-01-31")));
    THROWS(qc::InvalidInput, qc::split_lots(liable, 2027, {qc::Lot{D("2027-01-31"), 18}}, qc::LotChoice::fifo));
    CHECK_EQ(qc::holding_split(liable, 2027, 18, D("2027-02-01")).surrendered, 10);
    auto h = qc::holding_split(liable, 2027, 18, D("2027-03-01"));
    CHECK_EQ(h.surrendered, 10);
    CHECK_EQ(h.refundable, 5);
    CHECK_EQ(h.at_risk, 3);
    const auto prior = qc::holding_split(liable, 2027, 18, D("2027-03-01"), std::nullopt, 2);
    CHECK_EQ(prior.surrendered, 10);
    CHECK_EQ(prior.refundable, 3);
    CHECK_EQ(prior.at_risk, 5);
    const auto prepared = qc::prepare(liable);
    CHECK_EQ(prepared.split(2027, 18, D("2027-03-01"), std::nullopt, std::nullopt, 2).refundable, 3);
    CHECK_EQ(prepared.split_array(2027, 18, D("2027-03-01"), {D("2028-10-31")}, std::nullopt, 5).front().refundable, 0);
    CHECK(THROWS(qc::InvalidInput, qc::holding_split(liable, 2027, 18, D("2027-03-01"), std::nullopt, -1)));
    CHECK_EQ(h.cancelled_on, D("2029-11-01"));
    CHECK_EQ(h.surrender_by, D("2028-09-30"));
    CHECK(h.sell_back_by.valid());
    CHECK(h.at_risk_until.valid());

    // split_lots: account.md section 11 across lots, the worked case of the Rust and Python tests.
    std::vector<qc::Lot> lots = {{D("2027-03-01"), 12, E("80.00")}, {D("2027-06-01"), 6, E("70.00")},
                                 {D("2028-02-01"), 4, E("90.00")}};
    auto parts = [&](qc::LotChoice choice) {
        std::vector<std::array<std::int64_t, 3>> got;
        for (const auto &s : qc::split_lots(liable, 2027, lots, choice))
            got.push_back({s.surrendered, s.refundable, s.at_risk});
        return got;
    };
    using P = std::vector<std::array<std::int64_t, 3>>;
    CHECK((parts(qc::LotChoice::fifo) == P{{10, 2, 0}, {0, 3, 3}, {0, 0, 4}}));
    CHECK((parts(qc::LotChoice::cheapest_surrendered) == P{{4, 5, 3}, {6, 0, 0}, {0, 0, 4}}));
    CHECK_EQ(qc::split_lots(liable, 2027, lots, qc::LotChoice::fifo)[2].cancelled_on, D("2030-11-01"));
    auto one = qc::split_lots(liable, 2027, {qc::Lot{D("2027-03-01"), 18}}, qc::LotChoice::fifo);
    CHECK(one.size() == 1 && one[0].surrendered == h.surrendered && one[0].refundable == h.refundable &&
          one[0].at_risk == h.at_risk && one[0].cancelled_on == h.cancelled_on);
    CHECK(qc::split_lots(liable, 2027, std::vector<qc::Lot>{}, qc::LotChoice::fifo).empty());
    auto unpriced = THROWS(qc::InvalidInput, qc::split_lots(liable, 2027, {qc::Lot{D("2027-03-01"), 1}},
                                                            qc::LotChoice::cheapest_surrendered));
    if (unpriced) CHECK_EQ(unpriced->column().value_or(""), std::string("price"));
    auto late = THROWS(qc::InvalidInput, qc::split_lots(liable, 2027, {lots[0], qc::Lot{D("2028-10-01"), 1}},
                                                        qc::LotChoice::fifo));
    if (late) CHECK_EQ(late->row().value_or(-1), 1);
    CHECK(THROWS(qc::InvalidInput, qc::split_lots(liable, 2027, {qc::Lot{Date{2027, 2, 30}, 1}}, qc::LotChoice::fifo)));
    CHECK(THROWS(qc::InvalidInput, qc::split_lots(liable, 2027, {qc::Lot{D("2027-03-01"), 1, E("0.00")}},
                                                  qc::LotChoice::cheapest_surrendered)));
    CHECK(THROWS(qc::InvalidInput, qc::split_lots(liable, 2027, lots, static_cast<qc::LotChoice>(0))));
}

static void holding_columns() {
    // Days since 1970: round trips over every day of 1000..9999, and known anchors.
    CHECK_EQ(D("1970-01-01").days(), 0);
    CHECK_EQ(D("2027-01-01").days(), 20819);
    CHECK_EQ(D("1969-12-31").days(), -1);
    CHECK_EQ(Date::from_days(20819), D("2027-01-01"));
    bool round_trip = true;
    for (std::int32_t d = Date{1000, 1, 1}.days(); d <= Date{9999, 12, 31}.days(); ++d) {
        Date x = Date::from_days(d);
        round_trip = round_trip && x.valid() && x.days() == d;
    }
    CHECK(round_trip);

    // The Rust test's case (euets-c tests/abi.rs): a Q1 import reported late, on 2 April,
    // a Q2 import, and a forecast of another.
    const Date jan1 = Date::from_days(20819), may = Date::from_days(20953);
    std::vector<Import> imports = {{jan1, 60'000, 101, Date::from_days(20910)}, {may, 4'000, 20, may}};
    std::vector<Import> forecast = {{may, 4'000, 30, Date::from_days(20911)}};
    std::vector<Date> days;
    for (std::int32_t d : {20953, 20909, 20910, 20911, 21243, 20911}) days.push_back(Date::from_days(d));
    auto held = qc::holding(imports, days, forecast);
    CHECK((held == std::vector<std::int64_t>{61, 0, 51, 66, 0, 66}));
    CHECK_EQ(qc::holding(imports, days[3], forecast), 66);
    auto detail = qc::holding_details(imports, days, forecast);
    CHECK_EQ(detail[0].certificates, std::uint64_t(121));
    CHECK_EQ(detail[0].threshold_kg, std::uint64_t(50'000));
    CHECK_EQ(detail[0].percentage, std::uint64_t(50));
    CHECK_EQ(detail[0].first_year, 2027);

    // The same through columns read in place.
    const std::int32_t dates[] = {20819, 20953}, known[] = {20910, 20953}, plan_dates[] = {20953}, plan_known[] = {20911};
    const std::int64_t mass[] = {60'000, 4'000}, certificates[] = {101, 20}, plan_mass[] = {4'000}, plan_certificates[] = {30};
    const std::int32_t queries[] = {20953, 20909, 20910, 20911, 21243, 20911};
    auto cols = qc::holding_columns({dates, known, mass, certificates, 2}, {plan_dates, plan_known, plan_mass, plan_certificates, 1}, queries);
    std::vector<std::int64_t> q;
    for (const auto &c : cols) q.push_back(c.quantity);
    CHECK((q == held));

    const auto initial = qc::prepare({imports[0]}, forecast);
    const auto book = initial.append({imports[1]});
    const std::vector<std::vector<Import>> batches = {{imports[0]}, {imports[1]}};
    const std::vector<std::vector<Import>> plans = {forecast, {}};
    const auto reports = qc::holding(batches, days, plans);
    CHECK_EQ(reports.size(), std::size_t(2));
    const auto matrix = qc::holding_array({dates, known, mass, certificates, 2}, {1, 2}, queries,
                                          {plan_dates, plan_known, plan_mass, plan_certificates, 1}, {1, 1});
    auto both = reports[0];
    both.insert(both.end(), reports[1].begin(), reports[1].end());
    CHECK(matrix == both);
    THROWS(qc::InvalidInput, qc::holding_array({dates, known, mass, certificates, 2}, {2, 1}, queries));
    CHECK((reports[0] == initial.holding(days)));
    CHECK((reports[1] == held));
    CHECK((qc::holding(batches, may) == std::vector<std::int64_t>{51, 61}));
    CHECK_EQ(qc::holding({}, may), 0);
    THROWS(qc::InvalidInput, qc::holding(batches, days, std::vector<std::vector<Import>>{{}}));
    CHECK_EQ(initial.holding(may), 51);
    CHECK_EQ(book.holding(may), 61);
    CHECK((book.holding(days) == held));
    CHECK((book.holding_array(queries) == held));
    const auto direct = qc::Prepared::from_columns({dates, known, mass, certificates, 2},
                                                    {plan_dates, plan_known, plan_mass, plan_certificates, 1});
    CHECK((direct.holding_array(queries) == held));
    CHECK_EQ(book.surrender(2027).certificates, 121);
    CHECK_EQ(book.surrender(2027, std::nullopt, jan1).certificates, 0);
    CHECK_EQ(book.repurchase(2027, 200, may), 61);
    CHECK_EQ(book.split(2027, 200, may).at_risk, 18);
    CHECK(book.last_week(D("2027-06-30")));
    CHECK_EQ(book.batch({{2, may.ymd(), 0, 0, 0, 0, -1}}).front().quantity, 61);
    const qc::AuctionHistory history({{D("2027-04-06"), qc::Eur::from_cents(8000), 1000}});
    const auto priced = qc::prepare({}, {}, history);
    const qc::Calendar closed{{D("2027-04-12"), D("2027-04-19")}, std::nullopt};
    const auto shifted = qc::prepare({}, {}, history, closed).price(D("2027-04-14"));
    CHECK_EQ(shifted.published_on, D("2027-04-13"));
    CHECK(shifted.on_sale_from == D("2027-04-14"));
    CHECK(shifted.on_sale_until == D("2027-04-20"));
    CHECK_EQ(qc::price_in_force(history, D("2027-04-14"), closed).published_on, shifted.published_on);
    CHECK_EQ(priced.price(D("2027-04-14")).value.cents(), 8000);
    CHECK((priced.price_array({D("2027-04-14"), D("2027-04-15")}) == std::vector<std::int64_t>{8000, 8000}));
    CHECK((book.last_week_array({D("2027-06-30"), may}) == std::vector<std::uint8_t>{1, 0}));
    const auto annual = book.surrender_array(2027, {may, jan1, may}, 9);
    CHECK_EQ(annual[0].certificates, 9);
    CHECK_EQ(annual[1].certificates, 0);
    CHECK(annual[2].declared);
    CHECK((book.repurchase_array(2027, 200, {may, jan1}, 1) == std::vector<std::int64_t>{60, 0}));
    CHECK_EQ(book.split_array(2027, 200, may, {jan1, may}).back().at_risk, 18);
    CHECK(book.last_week_array({}).empty());
    THROWS(qc::InvalidInput, book.last_week_array({may, Date{2027, 2, 30}}));
    CHECK_EQ(priced.append(imports).price(D("2027-04-14")).value.cents(), 8000);
    THROWS(qc::InvalidInput, book.append({{may, -1, 2}}));
    THROWS(qc::InvalidInput, book.holding(Date{2027, 2, 30}));
    CHECK_EQ(book.holding(may), 61);

    // Without known_on an import counts from its date, as required_holding counts it.
    std::vector<Import> plain = {{D("2027-02-01"), 60'000, 101}, {D("2027-05-01"), 10'000, 20}};
    CHECK_EQ(qc::holding(plain, D("2027-05-02")), qc::required_holding(plain, D("2027-05-02")));
    CHECK(qc::holding_columns({}, {}, {}).empty());

    // Refusals name the table, row and column, or the day.
    auto e1 = THROWS(qc::InvalidInput, qc::holding(imports, days, {{may, 1, 1}}));
    if (e1) {
        CHECK_EQ(e1->table().value_or(""), std::string("forecast"));
        CHECK_EQ(e1->column().value_or(""), std::string("known_on"));
    }
    auto e2 = THROWS(qc::InvalidInput, qc::holding(imports, days, {{may, 1, 1, may}}));
    if (e2) CHECK_EQ(e2->table().value_or(""), std::string("forecast"));
    auto e3 = THROWS(qc::InvalidInput, qc::holding({imports[0], {may, -1, 1}}, days));
    if (e3) {
        CHECK_EQ(e3->row().value_or(-1), 1);
        CHECK_EQ(e3->column().value_or(""), std::string("mass_kg"));
    }
    auto e4 = THROWS(qc::InvalidInput, qc::holding(imports, std::vector<Date>{may, Date{2027, 2, 30}}));
    if (e4) CHECK_EQ(e4->detail("batch_index").value_or(""), std::string("1"));
    auto e5 = THROWS(qc::InvalidInput, qc::holding({{Date{2027, 2, 30}, 1, 1}}, may));
    if (e5) CHECK_EQ(e5->column().value_or(""), std::string("date"));
}

static void batch() {
    std::vector<ets_observation> obs(1);
    obs[0].row = ets_import{20270201, 0, 60'000, 101};
    obs[0].known_on = 20270201;
    std::vector<ets_query> q(3);
    q[0].kind = 1;
    q[0].as_of = 20270126;
    q[1].kind = 2;
    q[1].as_of = 20270502;
    q[2].kind = 4;
    q[2].year = 2027;
    q[2].declared = -1;
    auto answers = qc::batch(q, obs, qc::AuctionHistory(two_weeks));
    CHECK_EQ(answers.size(), std::size_t(3));
    CHECK_EQ(answers[0].price.value_micros, INT64_C(83000000));
    CHECK_EQ(answers[1].quantity, 51);
    CHECK_EQ(answers[2].due.certificates, 101);
    q[1].kind = -1;  // Unknown kind. ABI 4.10 assigns 9 to weekly replay.
    auto e = THROWS(qc::InvalidInput, qc::batch(q, obs, qc::AuctionHistory(two_weeks)));
    if (e) CHECK_EQ(e->detail("batch_index").value_or(""), std::string("1"));
    CHECK(qc::batch({}, {}).empty());
}

// `d` and `n` days later, within one year.
static Date plus(Date d, int n) {
    static const int length[] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
    for (; n > 0; --n)
        if (++d.day > length[d.month - 1] + (d.month == 2 && d.year % 4 == 0)) d = {d.year, d.month + 1, 1};
    return d;
}

// One holiday in a column of days refuses that day alone; the others are priced.
static void rows() {
    std::vector<Auction> weekly;
    for (int k = 0; k < 8; ++k)
        weekly.push_back({plus(D("2027-03-02"), 7 * k), E((std::to_string(80 + k) + ".00").c_str()), 1000});
    std::vector<Date> days;
    for (int n = 0; n < 35; ++n) days.push_back(plus(D("2027-03-15"), n));
    const qc::Calendar holiday{{D("2027-03-16")}, std::nullopt};
    const auto book = qc::prepare({}, {}, qc::AuctionHistory(weekly), holiday);
    const auto out = book.price_rows(days);
    CHECK_EQ(out.size(), days.size());
    std::vector<Date> priced_days;
    for (std::size_t i = 0; i < out.size(); ++i) {
        CHECK_EQ(out[i].ok(), i != 1);
        if (i != 1) priced_days.push_back(days[i]);
    }
    const auto priced = book.price_array(priced_days);
    for (std::size_t i = 0, j = 0; i < out.size(); ++i)
        if (out[i]) CHECK_EQ(out[i].value(), priced[j++]);
    const auto refused = out[1].error();
    CHECK(refused.has_value());
    if (refused) {
        CHECK_EQ(refused->kind(), std::string("MissingFixing"));
        CHECK_EQ(refused->detail("reason").value_or(""), std::string("holidays"));
        CHECK_EQ(refused->detail("batch_index").value_or(""), std::string("1"));
        // A wait cites the article, as the typed result does.
        CHECK_EQ(refused->detail("rule").value_or(""), std::string(qc::CertificatePrice::rule));
        CHECK_EQ(refused->detail("rule_url").value_or(""), std::string(qc::CertificatePrice::rule_url));
        // And the readings of open law the price depends on, R-6 among them.
        CHECK_EQ(refused->detail("readings").value_or(""), std::string(qc::CertificatePrice::readings));
        // Word for word the strict error, for the whole column and for the day alone.
        auto strict = THROWS(qc::MissingFixing, book.price_array(days));
        if (strict) CHECK_EQ(strict->detail_json(), refused->detail_json());
        auto alone = THROWS(qc::MissingFixing, book.price(D("2027-03-16")));
        if (alone) CHECK_EQ(std::string(alone->what()), std::string(refused->what()));
    }
    // value() on a refused row throws its class.
    auto thrown = THROWS(qc::MissingFixing, out[1].value());
    if (thrown) CHECK_EQ(thrown->reason().value_or(""), std::string("holidays"));
    CHECK(book.batch_rows({}).empty());

    // The free batch, and a malformed query among good ones.
    std::vector<ets_observation> obs(1);
    obs[0].row = ets_import{20270201, 0, 60'000, 101};
    obs[0].known_on = 20270201;
    std::vector<ets_query> q(3);
    q[0].kind = 1;
    q[0].as_of = 20270126;
    q[1].kind = -1;
    q[2].kind = 4;
    q[2].year = 2027;
    q[2].declared = -1;
    const auto mixed = qc::batch_rows(q, obs, qc::AuctionHistory(two_weeks));
    CHECK(mixed[0] && !mixed[1] && mixed[2]);
    if (mixed[0]) CHECK_EQ(mixed[0].value().price.value_micros, INT64_C(83000000));
    if (mixed[2]) CHECK_EQ(mixed[2].value().due.certificates, 101);
    auto bad = THROWS(qc::InvalidInput, mixed[1].value());
    auto strict = THROWS(qc::InvalidInput, qc::batch(q, obs, qc::AuctionHistory(two_weeks)));
    if (bad && strict) CHECK_EQ(bad->detail_json(), strict->detail_json());
    // A bad table is not a row's refusal: the call throws.
    std::vector<Auction> broken = {{D("2027-01-12"), E("80.00"), 0}};
    THROWS(qc::InvalidInput, qc::batch_rows(q, obs, qc::AuctionHistory(broken)));
    CHECK(qc::batch_rows({}, {}).empty());
}

static void threads() {
    // The last error is per thread: concurrent refusals and answers do not mix.
    std::vector<std::thread> pool;
    std::vector<int> ok(8, 0);
    for (int t = 0; t < 8; ++t) {
        pool.emplace_back([t, &ok] {
            int good = 0;
            for (int n = 0; n < 200; ++n) {
                try {
                    if (t % 2) {
                        (void)qc::price_in_force(std::vector<Auction>{}, D("2027-04-07"));
                    } else {
                        good += qc::price_in_force(two_weeks, D("2027-01-26")).value == E("83.00");
                        (void)qc::required_holding({{D("2027-02-01"), -1, 1}}, D("2027-05-02"));
                    }
                } catch (const qc::MissingFixing &e) {
                    good += contains(e.what(), "2027-04-07");
                } catch (const qc::InvalidInput &e) {
                    good += e.column().value_or("") == "mass_kg" ? 0 : -1000;
                }
            }
            ok[static_cast<std::size_t>(t)] = good;
        });
    }
    for (auto &th : pool) th.join();
    for (int v : ok) CHECK_EQ(v, 200);
}

static void dated_accounts() {
    using A = qc::Action;
    const auto jan = D("2027-01-01");
    const auto apr = D("2027-04-01");
    const auto may = D("2027-05-01");
    auto base = qc::prepare_accounts({{"A",{A::import_goods,jan,1,jan,40,60000}},
                                      {"B",{A::import_goods,jan,1,jan,20,30000}}});
    auto changed = base.append({{"A",{A::import_goods,jan,1,may,71,60000}}});
    const auto quantities = changed.holding({{"A",apr},{"B",may},{"A",may}});
    CHECK((quantities == std::vector<std::int64_t>{20,0,36}));
    CHECK_EQ(base.for_account("A").holding(may), 20);
    THROWS(qc::InvalidInput, base.for_account("missing"));
    const auto empty = qc::prepare().with_history({}).account(apr, 2027, 2027);
    CHECK(empty.held == 0 && empty.eligible == 0 && empty.reason == "no_inventory");
    const qc::HoldingQuery mixed[] = {{"A",apr},{"missing",may},{"B",may},{"A",may}};
    const auto partial = changed.holding_rows(mixed);
    CHECK(partial.size() == 4 && partial[0].value() == 20 && !partial[1] &&
          partial[2].value() == 0 && partial[3].value() == 36);
    const auto missing = THROWS(qc::InvalidInput, partial[1].value());
    if (missing) {
        CHECK(missing->detail("account_id") == "missing");
        CHECK(missing->detail("reason") == "unknown_account");
        CHECK(missing->detail("batch_index") == "1");
    }
    const auto strict = THROWS(qc::InvalidInput, changed.holding(mixed));
    if (strict && missing) CHECK_EQ(strict->detail_json(), missing->detail_json());
    THROWS(qc::InvalidInput, base.append({{"A",{A::withdraw,jan,1}}}));
    auto member = changed.for_account("A").with_history({{A::authorise,jan}, {A::buy,apr,0,apr,12,0,1}});
    auto state = member.account(may, 2027, 2027);
    CHECK(state.held == 12 && state.shortfall == 24 && state.due == 71);
    CHECK_EQ(state.remaining_cap, 12u);
    CHECK_EQ(member.account(D("2029-11-01"), 2027, 2027).remaining_cap, 0u);
    CHECK_EQ(member.account(may, 2027, 2027).remaining_cap, state.remaining_cap);
    auto dates = qc::last_week(D("2027-03-23"), 2, {}, qc::explain);
    CHECK(dates.last_week && dates.latest_decision == D("2027-03-23") && dates.estimated_fill == D("2027-03-25"));
    auto window = member.order_valid(D("2027-04-16"), D("2027-04-20"), qc::explain);
    CHECK(window.reason == "outside_window" && window.last_valid_fill == D("2027-04-19"));
    const auto day = D("2027-04-06");
    const auto then = D("2027-04-13");
    const auto now = D("2027-04-15");
    std::vector<qc::Auction> sales{{day,Eur::parse("80"),10},{day,Eur::parse("85"),10,"EU",false,now}};
    qc::AuctionHistory history(sales);
    CHECK_EQ(qc::price_in_force(history,then).value.cents(),8000);
    CHECK_EQ(qc::prepare({}, {}, history).price(now).value.cents(),8500);
    auto fx = qc::fixing(sales, {{"2027-W14",then},{"2027-W14",now}});
    CHECK(fx.size() == 2 && fx[0].computed_cents == 8000 && fx[1].computed_cents == 8500);
    const ets_query question{1,20270415,0,0,0,0,-1};
    CHECK_EQ(qc::batch({question},{},history)[0].price.value_micros,85000000);
    CHECK(qc::batch_rows({question},{},history)[0]);
}

static void prepared_token_lifetime() {
    ets_prepared *book = nullptr;
    CHECK_EQ(ets_prepare(nullptr, nullptr, nullptr, nullptr, nullptr, 0,
                         nullptr, nullptr, nullptr, nullptr, 0, nullptr, 0,
                         nullptr, 0, nullptr, 0, &book), ETS_OK);
    CHECK(book != nullptr);
    CHECK_EQ(ets_prepared_free(reinterpret_cast<ets_prepared *>(&book)), ETS_E_INVALID_INPUT);
    CHECK_EQ(ets_prepared_free(book), ETS_OK);
    CHECK_EQ(ets_prepared_free(book), ETS_E_INVALID_INPUT);
    CHECK_EQ(ets_prepared_free(nullptr), ETS_OK);
}

int main() {
    prepared_token_lifetime();
    dated_accounts();
    values();
    observed_fixings();
    review_fixes();
    timing();
    price();
    price_errors();
    holding();
    last_week();
    obligation();
    holding_columns();
    batch();
    rows();
    threads();
    if (failures) {
        std::fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    std::printf("quant_cbam C++: all checks passed (engine %s)\n", qc::engine_version().c_str());
    return 0;
}
