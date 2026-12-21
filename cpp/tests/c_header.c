/* The C header on its own: a price, a fixing and a refusal through the C interface. */
#include "quant_cbam.h"

#include <stdio.h>
#include <string.h>

int main(void) {
    ets_auction a[2];
    struct ets_certificate_price p;
    ets_query price = {1, 20270414, 0, 0, 0, 0, -1};
    ets_sale_dates dates;
    ets_quote_timing timing;
    ets_fixing_request request = {"2027-W14", 20270412, ETS_INDEX_CBAM, 0, 0};
    ets_published release = {"2027-W14", 20270412, 0, 83050000};
    ets_fixing_result observed;
    ets_status s;
    ets_import imp;
    ets_lot lots[2];
    struct ets_holding_split parts[2];
    memset(a, 0, sizeof a);
    a[0].date = 20270406; a[0].price_micros = 80000000; a[0].volume_t = 1000; strcpy(a[0].platform, "EU");
    a[1].date = 20270408; a[1].price_micros = 84000000; a[1].volume_t = 3000; strcpy(a[1].platform, "EU");
    if ((ets_abi_version() >> 16) != (ETS_ABI_VERSION >> 16) || ets_abi_version() < ETS_ABI_VERSION) {
        fprintf(stderr, "ABI mismatch\n");
        return 1;
    }
    if (offsetof(ets_published, price_micros) != 24 || offsetof(ets_fixing_request, partial) != 24 ||
        offsetof(ets_fixing_result, carried_from) != 48) {
        fprintf(stderr, "fixing layout mismatch\n");
        return 1;
    }
    s = ets_fixing(a, 2, &release, 1, &request, &observed);
    if (s != ETS_OK || observed.value_micros != 83050000 || observed.status != ETS_PRICE_PUBLISHED ||
        observed.computed_cents != 8300 || observed.published_cents != 8305 || !observed.complete ||
        strcmp(observed.period, request.period) != 0 || observed.carried_from[0] != 0) {
        fprintf(stderr, "fixing: status %d, %s\n", (int)s, ets_last_error());
        return 1;
    }
    s = ets_price_in_force(a, 2, 20270414, NULL, 0, NULL, 0, &p);
    if (s != ETS_OK || p.value_micros != 83000000 || p.status != ETS_PRICE_COMPUTED || strcmp(p.week, "2027-W14") != 0) {
        fprintf(stderr, "price: status %d, %s\n", (int)s, ets_last_error());
        return 1;
    }
    s = ets_price_windows(NULL, &price, 1, NULL, 0, &dates);
    if (s != ETS_OK || dates.published_on != 20270412 ||
        dates.on_sale_from != 20270413 || dates.on_sale_until != 20270419) {
        fprintf(stderr, "price dates: status %d, %s\n", (int)s, ets_last_error());
        return 1;
    }
    s = ets_price_timing(NULL, &price, 1, NULL, 0, &timing);
    if (s != ETS_OK || timing.on_sale_until != dates.on_sale_until || timing.next_change != 20270420) {
        fprintf(stderr, "timing: status %d, %s\n", (int)s, ets_last_error());
        return 1;
    }
    s = ets_price_in_force(NULL, 0, 20270414, NULL, 0, NULL, 0, &p);
    if (s != ETS_E_MISSING_FIXING || strstr(ets_last_error_json(), "\"kind\":\"MissingFixing\"") == NULL) {
        fprintf(stderr, "refusal: status %d, %s\n", (int)s, ets_last_error_json());
        return 1;
    }
    memset(&imp, 0, sizeof imp);
    imp.date = 20270201; imp.mass_kg = 60000; imp.certificates = 10;
    s = ets_holding_split_with_repurchases(&imp, 1, 2027, 18, 20270301, -1, 2, parts);
    if (s != ETS_OK || parts[0].surrendered != 10 || parts[0].refundable != 3 || parts[0].at_risk != 5) {
        fprintf(stderr, "prior repurchases: status %d, %s\n", (int)s, ets_last_error());
        return 1;
    }
    memset(lots, 0, sizeof lots);
    lots[0].bought = 20270301; lots[0].quantity = 12; lots[0].price_micros = 80000000;
    lots[1].bought = 20270601; lots[1].quantity = 6; lots[1].price_micros = 70000000;
    s = ets_split_lots(&imp, 1, 2027, lots, 2, -1, ETS_LOT_CHEAPEST_SURRENDERED, parts);
    if (s != ETS_OK || parts[0].surrendered != 4 || parts[0].refundable != 5 || parts[0].at_risk != 3 ||
        parts[1].surrendered != 6 || parts[1].cancelled_on != 20291101) {
        fprintf(stderr, "split lots: status %d, %s\n", (int)s, ets_last_error());
        return 1;
    }
    puts("quant_cbam C header: ok");
    return 0;
}
