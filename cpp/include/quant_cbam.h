/*
 * quant_cbam.h: the C interface of libeuets_c (crate engine/crates/euets-c).
 *
 * The Rust definitions in engine/crates/euets-c/src are the source of truth. This header
 * copies them; QC_LAYOUT below pins each struct's size, and the Rust test
 * engine/crates/euets-c/tests/header.rs checks those sizes, the constants and the function
 * names against the crate. Change both together.
 *
 * Most C++ callers want quant_cbam.hpp, which wraps this header.
 *
 * Money: EUR 1 = 100 cents = 1,000,000 micros. EUR 83.05 is 83050000 in
 * price_micros or value_micros, but 8305 in computed_cents or published_cents.
 * Submit whole-cent auction and publication prices (multiples of 10000 micros).
 * Certificates are whole tonnes CO2e, mass is kg, dates are YYYYMMDD (20270414 is 14 April 2027).
 * Every function returns ETS_OK (0) or an error status; on an error,
 * ets_last_error() and ets_last_error_json() describe it on the calling thread.
 */
#ifndef QUANT_CBAM_H
#define QUANT_CBAM_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ABI version: major in the high 16 bits, minor in the low 16. */
#define ETS_ABI_VERSION 0x0004000du

typedef int32_t ets_status;

#define ETS_OK 0
#define ETS_E_INVALID_INPUT 1
#define ETS_E_MISSING_AUCTION 2
#define ETS_E_MISSING_FIXING 3
#define ETS_E_NULL_ARGUMENT 100
#define ETS_E_INTERNAL 201

#define ETS_AUCTION_INFER 0
#define ETS_AUCTION_SUCCESSFUL 1
#define ETS_AUCTION_SCHEDULED 2
#define ETS_AUCTION_CANCELLED 3

#define ETS_PRICE_COMPUTED 1
#define ETS_PRICE_PUBLISHED 2
#define ETS_PRICE_CARRIED 3
#define ETS_PRICE_PARTIAL 4
#define ETS_PRICE_RECONSTRUCTED 6

#define ETS_INDEX_CBAM 0
#define ETS_INDEX_AUCTION 1

/* ets_split_lots: which lots are used. The regulation does not say, so there is no default. */
#define ETS_LOT_FIFO 1                 /* oldest surrendered first; of the rest, oldest sold back first */
#define ETS_LOT_CHEAPEST_SURRENDERED 2 /* cheapest surrendered first; of the rest, dearest sold back first */

/* One auction. */
typedef struct ets_auction {
    int32_t date;          /* YYYYMMDD */
    int32_t status;        /* ETS_AUCTION_* */
    int64_t price_micros;  /* EUR micros, whole cents; 0 means no price */
    int64_t volume_t;      /* allowances, > 0 */
    char platform[8];      /* label such as "EU", NUL-padded; same-day auctions need distinct labels */
} ets_auction;

/* ABI 4.5. NUL-pad ASCII labels. Dates are YYYYMMDD. Set reserved to zero.
 * Use a date, ISO week, month, quarter, half or year (e.g. 2027-W14, 2027Q1, 2027H1).
 * Give actual release dates and positive whole-cent prices in micros.
 * index is ETS_INDEX_CBAM or ETS_INDEX_AUCTION (no releases), partial is 0 or 1.
 * The result keeps four decimal places in micros. Absent cents are -1.
 * status is ETS_PRICE_*, complete is 0 for partial and 1 otherwise.
 * carried_from is empty without a carry. On failure out is unchanged. */
typedef struct ets_published {
    char period[16];
    int32_t published_on;
    int32_t reserved;
    int64_t price_micros;
} ets_published;

typedef struct ets_fixing_request {
    char period[16];
    int32_t as_of;
    int32_t index;
    int32_t partial;
    int32_t reserved;
} ets_fixing_request;

typedef struct ets_fixing_result {
    int64_t value_micros;    /* EUR x 1000000, including sub-cent averages */
    int64_t computed_cents;   /* whole cents, -1 if absent */
    int64_t published_cents;  /* whole cents, -1 if absent */
    int32_t status;
    int32_t complete;
    char period[16];
    char carried_from[16];
} ets_fixing_result;

ets_status ets_fixing(const ets_auction *auctions, size_t auction_count,
                      const ets_published *published, size_t published_count,
                      const ets_fixing_request *request, ets_fixing_result *out);

/* The CBAM certificate price payable on a day. */
typedef struct ets_certificate_price {
    int64_t value_micros;      /* EUR micros, whole cents */
    int32_t status;            /* ETS_PRICE_* */
    int32_t week_start;        /* YYYYMMDD */
    char week[16];             /* "2027-W05", NUL-padded */
    int32_t source_week_start; /* YYYYMMDD */
    int32_t reserved;
    char source_week[16];      /* NUL-padded */
} ets_certificate_price;

/* Scheduled weekly publication and inclusive sale dates, YYYYMMDD.
 * Both sale dates are zero for a quote expiring before 1 February 2027. */
typedef struct ets_sale_dates {
    int32_t published_on;
    int32_t on_sale_from;
    int32_t on_sale_until;
} ets_sale_dates;

/* Like ets_sale_dates, followed by the first day of the next weekly quote. */
typedef struct ets_quote_timing {
    int32_t published_on;
    int32_t on_sale_from;
    int32_t on_sale_until;
    int32_t next_change;
} ets_quote_timing;

/* One import of CBAM goods. */
typedef struct ets_import {
    int32_t date;         /* YYYYMMDD */
    int32_t reserved;     /* zero */
    int64_t mass_kg;
    int64_t certificates; /* whole certificates, after free allocation */
} ets_import;

/* What to surrender for one import year. Write `struct ets_surrender_due`: the function
 * ets_surrender_due has the same name, so there is no typedef. */
struct ets_surrender_due {
    int64_t certificates;
    int32_t deadline; /* YYYYMMDD */
    int32_t liable;   /* 0 or 1 */
    int32_t declared; /* 0 or 1 */
    int32_t reserved;
};

/* A lot split by what becomes of it. Write `struct ets_holding_split`, as above. */
struct ets_holding_split {
    int64_t surrendered;
    int64_t refundable;
    int64_t at_risk;
    int32_t surrender_by;  /* YYYYMMDD */
    int32_t sell_back_by;  /* YYYYMMDD */
    int32_t at_risk_until; /* YYYYMMDD */
    int32_t cancelled_on;  /* YYYYMMDD */
    int64_t reserved;
};

/* One purchase for ets_split_lots. price_micros: the price paid per certificate, or -1 if not
   given (ETS_LOT_FIFO only). */
typedef struct ets_lot {
    int32_t bought; /* YYYYMMDD */
    int32_t reserved;
    int64_t quantity;
    int64_t price_micros;
} ets_lot;

/* An import and the first day it was known (for ets_batch). */
typedef struct ets_observation {
    ets_import row;
    int32_t known_on; /* YYYYMMDD */
    int32_t forecast; /* 1 forecast, 0 actual */
} ets_observation;

/* One query of ets_batch. Unused parameters are zero.
 * Kind 3: quantity is the clearing lag in working days.
 * Kind 6: quantity is the remaining lot. repurchased is the number already
 * sold back across its purchase year. Set it to zero if there were none.
 * Kind 7: advance as_of by quantity working days, answer.quantity is YYYYMMDD.
 * Kind 8: as_of is placement, purchased_on is clearing, answer.quantity is 0/1.
 * Kinds 9 and 10: hypothetical weekly price and order validity respectively.
 * 11 and 14: last valid fill (live or as-if), 12: latest decision, 13: quarter end.
 * These return YYYYMMDD in quantity or zero if unavailable. Kind 7 takes signed n.
 * Same fields as kinds 1 and 8. Whole historical weeks, no live opening dates. */
typedef struct ets_query {
    int32_t kind; /* 1 price, 2 holding, 3 last week, 4 surrender, 5 repurchase, 6 split */
    int32_t as_of;
    int32_t year;
    int32_t purchased_on;
    int64_t quantity;
    int64_t repurchased;
    int64_t declared; /* -1 for the estimate */
} ets_query;

/* One answer of ets_batch. Only the requested result is populated. */
typedef struct ets_answer {
    ets_certificate_price price;
    struct ets_surrender_due due;
    struct ets_holding_split split;
    int64_t quantity;
    uint64_t mass_kg;
    uint64_t prior_kg;
    uint64_t certificates;
    uint64_t threshold_kg;
    uint64_t percentage;
    int32_t first_year;
    int32_t reserved;
} ets_answer;

uint32_t ets_abi_version(void);
const char *ets_engine_version(void);
/* On an internal panic the host's panic hook runs before the library catches
 * the fault. Rust's default hook may print the location and message to stderr.
 * ets_last_error() includes the panic message when available. The unwind
 * payload does not supply the fault's source file or line. */
const char *ets_last_error(void);
/* The last error as JSON: code, kind and message, and the details it has. A refusal from a rule
   also has rule and rule_url, the article it applies (ABI 4.12); an error about a row of the
   data passed in (it has table, row and column) has neither. */
const char *ets_last_error_json(void);

ets_status ets_price_in_force(const ets_auction *auctions, size_t auction_count, int32_t as_of,
                              const int32_t *holidays, size_t holiday_count,
                              const int32_t *no_auction_weeks, size_t no_auction_week_count,
                              ets_certificate_price *out);

ets_status ets_required_holding(const ets_import *imports, size_t import_count, int32_t as_of,
                                int64_t *out);

ets_status ets_last_week_of_quarter(int32_t as_of, const int32_t *holidays, size_t holiday_count,
                                    int32_t *out);

/* The published C ABI uses the same name for a function and its result
   struct tag. GCC's C++ front end diagnoses the two tags as shadowed. */
#if defined(__cplusplus) && defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wshadow"
#endif
ets_status ets_surrender_due(const ets_import *imports, size_t import_count, int32_t year,
                             int64_t declared, struct ets_surrender_due *out);

ets_status ets_repurchase_cap(const ets_import *imports, size_t import_count, int32_t year,
                              int64_t bought, int64_t repurchased, int32_t as_of, int64_t *out);

/* One isolated lot before any sell-back. The refund is an upper bound if
 * other lots share the purchase year. Use ets_split_lots for related lots. */
ets_status ets_holding_split(const ets_import *imports, size_t import_count, int32_t year,
                             int64_t quantity, int32_t bought, int64_t declared,
                             struct ets_holding_split *out);
/* Same result for a remaining lot after prior returns from the purchase year.
 * repurchased reduces the annual cap and may exceed this lot's quantity. */
ets_status ets_holding_split_with_repurchases(const ets_import *imports, size_t import_count,
                                              int32_t year, int64_t quantity, int32_t bought,
                                              int64_t declared, int64_t repurchased,
                                              struct ets_holding_split *out);

#if defined(__cplusplus) && defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif

/* What becomes of each of lot_count lots for the imports of `year`, sharing one obligation and
   one sell-back cap per purchase year: out[i] for lots[i]. choice is ETS_LOT_FIFO or
   ETS_LOT_CHEAPEST_SURRENDERED. out must hold lot_count values. */
ets_status ets_split_lots(const ets_import *imports, size_t import_count, int32_t year,
                          const ets_lot *lots, size_t lot_count, int64_t declared, int32_t choice,
                          struct ets_holding_split *out);

/* The 50% holding on many days at once, from column arrays (Arrow and NumPy layouts).
   Dates here are signed days since 1970-01-01 (Arrow Date32); the queries too.
   Actual imports: known_on may be NULL, meaning each was known on its import date.
   Forecasts: every known_on is required and before its date. Mass in kg, whole
   import certificates. Inputs stay immutable for the call; `out` holds query_count answers:
   quantity, mass_kg, prior_kg, certificates, threshold_kg, percentage, first_year. */
ets_status ets_holding_columns(const int32_t *dates, const int32_t *known_on,
                               const int64_t *mass_kg, const int64_t *certificates,
                               size_t row_count,
                               const int32_t *forecast_dates, const int32_t *forecast_known_on,
                               const int64_t *forecast_mass_kg, const int64_t *forecast_certificates,
                               size_t forecast_count,
                               const int32_t *queries, size_t query_count, ets_answer *out);

/* Same units and lifetime as ets_holding_columns. Each ends array contains
   update_count cumulative row counts, nondecreasing through the table length.
   A repeated end adds no rows. Supply update_count * query_count separate
   writable int64 certificate counts, by update then date. No writes on error. */
ets_status ets_holding_updates(const int32_t *dates, const int32_t *known_on,
                               const int64_t *mass_kg, const int64_t *certificates, size_t row_count,
                               const int32_t *forecast_dates, const int32_t *forecast_known_on,
                               const int64_t *forecast_mass_kg, const int64_t *forecast_certificates, size_t forecast_count,
                               const size_t *actual_ends, const size_t *plan_ends, size_t update_count,
                               const int32_t *queries, size_t query_count, int64_t *out);

/* Each successful prepare returns one independent owned snapshot. NULL parent
   creates one. A live parent appends imports and forecasts, retaining the market
   (pass NULL and zero for market inputs). No caller input buffers are retained.
   Import and holding dates are Date32, auction and calendar dates YYYYMMDD. */
typedef struct ets_prepared ets_prepared;
/* One declarant per handle. Dates YYYYMMDD, mass kg, quantities whole certificates.
 * Kinds: 0 withdraw, 1 import, 2 forecast, 3 authorise, 4 buy, 5 declare,
 * 6 surrender, 7 repurchase. Positive record keys replace, zero adds.
 * Purchase vintage 2026 selects the special class, zero selects ordinary.
 * A successful handle is released once with ets_prepared_free. */
typedef struct ets_event {
    int32_t kind, date, known_on, year, vintage, reserved;
    int64_t record, lot, mass_kg, quantity;
} ets_event;
typedef struct ets_balance {
    uint64_t held, required, shortfall, due, surrendered, outstanding;
    uint64_t vintage_held, remaining_cap, eligible, cancelled, repurchased;
    uint64_t reason; /* 0 available, 1 closed, 2 empty, 3 cap exhausted, 4 surrender pending */
} ets_balance;
ets_status ets_history(const ets_prepared *parent, const ets_event *rows, size_t count, ets_prepared **out);
ets_status ets_statement(const ets_prepared *book, int32_t as_of, int32_t import_year,
                         int32_t vintage, ets_balance *out);
/* One known_on per auction, zero means sale day. */
ets_status ets_disclosures(const ets_prepared *parent, const int32_t *known, size_t count, ets_prepared **out);
ets_status ets_fixing_known(const int32_t *known, const ets_auction *auctions, size_t auction_count,
                            const ets_published *published, size_t published_count,
                            const ets_fixing_request *request, ets_fixing_result *out);
ets_status ets_prepare(const ets_prepared *parent,
                       const int32_t *dates, const int32_t *known, const int64_t *mass, const int64_t *certificates, size_t count,
                       const int32_t *plan_dates, const int32_t *plan_known, const int64_t *plan_mass,
                       const int64_t *plan_certificates, size_t plan_count,
                       const ets_auction *auctions, size_t auction_count, const int32_t *closed, size_t closed_count,
                       const int32_t *quiet, size_t quiet_count, ets_prepared **out);
/* Price queries (live kind 1 or hypothetical kind 9) in order. Use the book's calendar with holiday_count
 * zero, or a NULL book with Commission holidays. No output on error. */
ets_status ets_price_windows(const ets_prepared *book, const ets_query *queries, size_t count,
                             const int32_t *holidays, size_t holiday_count, ets_sale_dates *out);
ets_status ets_price_timing(const ets_prepared *book, const ets_query *queries, size_t count,
                            const int32_t *holidays, size_t holiday_count, ets_quote_timing *out);
ets_status ets_prepared_query(const ets_prepared *book, const ets_query *queries, size_t count, ets_answer *out);
/* As ets_prepared_query, but each query on its own (ABI 4.8): status[i] is ETS_OK and out[i]
 * the answer, or the query's refusal status and a zeroed answer. Only a problem with the call
 * itself fails it, writing nothing. A refused query's message is not kept: ask
 * ets_prepared_query for that query alone. */
ets_status ets_prepared_query_rows(const ets_prepared *book, const ets_query *queries, size_t count,
                                   ets_answer *out, ets_status *status);
ets_status ets_prepared_holding(const ets_prepared *book, const int32_t *dates, size_t count, int64_t *out);
/* Release each opaque token once. NULL succeeds. Since ABI 4.13, unknown
 * and already released handles return ETS_E_INVALID_INPUT. Never dereference
 * a token or pass it to free(). Tokens are never reused. On 32-bit targets
 * the library can issue 16,777,215 handles in total across ets_prepare,
 * ets_history and ets_disclosures. Further creation returns ETS_E_INTERNAL. */
ets_status ets_prepared_free(ets_prepared *book);

ets_status ets_batch(const ets_query *queries, size_t query_count,
                     const ets_observation *observations, size_t observation_count,
                     const ets_auction *auctions, size_t auction_count,
                     const int32_t *holidays, size_t holiday_count,
                     const int32_t *no_auction_weeks, size_t no_auction_week_count,
                     ets_answer *out);
/* As ets_batch, but each query on its own (ABI 4.8), as ets_prepared_query_rows. A bad table
 * row still fails the whole call. */
ets_status ets_batch_rows(const ets_query *queries, size_t query_count,
                          const ets_observation *observations, size_t observation_count,
                          const ets_auction *auctions, size_t auction_count,
                          const int32_t *holidays, size_t holiday_count,
                          const int32_t *no_auction_weeks, size_t no_auction_week_count,
                          ets_answer *out, ets_status *status);

#ifdef __cplusplus
} /* extern "C" */
#endif

/* Struct sizes, as Rust lays them out. tests/header.rs reads these lines. */
#if defined(__cplusplus)
#define QC_LAYOUT(type, size) static_assert(sizeof(type) == (size), #type " size differs from Rust")
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
#define QC_LAYOUT(type, size) _Static_assert(sizeof(type) == (size), #type " size differs from Rust")
#else
#define QC_LAYOUT(type, size) extern char qc_layout_check[sizeof(type) == (size) ? 1 : -1]
#endif
QC_LAYOUT(ets_auction, 32);
QC_LAYOUT(ets_certificate_price, 56);
QC_LAYOUT(ets_sale_dates, 12);
QC_LAYOUT(ets_quote_timing, 16);
QC_LAYOUT(ets_event, 56);
QC_LAYOUT(ets_balance, 96);
#if defined(__cplusplus)
static_assert(offsetof(ets_quote_timing, next_change) == 12, "next change offset differs from Rust");
static_assert(offsetof(ets_sale_dates, published_on) == 0 &&
              offsetof(ets_sale_dates, on_sale_from) == 4 &&
              offsetof(ets_sale_dates, on_sale_until) == 8, "sale dates differ from Rust");
#endif
QC_LAYOUT(ets_import, 24);
QC_LAYOUT(struct ets_surrender_due, 24);
QC_LAYOUT(struct ets_holding_split, 48);
QC_LAYOUT(ets_lot, 24);
QC_LAYOUT(ets_observation, 32);
QC_LAYOUT(ets_query, 40);
QC_LAYOUT(ets_answer, 184);
QC_LAYOUT(ets_published, 32);
QC_LAYOUT(ets_fixing_request, 32);
QC_LAYOUT(ets_fixing_result, 64);
#undef QC_LAYOUT

#endif /* QUANT_CBAM_H */
