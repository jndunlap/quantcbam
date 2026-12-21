// The smallest real use of the installed package: one answer from each kind of call, checked.
#include <quant_cbam.hpp>

#include <cstdio>
#include <vector>

namespace qc = quant_cbam;

int main() {
    std::vector<qc::Import> imports = {
        {qc::Date{2027, 2, 1}, 60'000, 101},
        {qc::Date{2027, 5, 1}, 10'000, 20},
    };
    const std::int64_t holding = qc::required_holding(imports, qc::Date{2027, 5, 2});

    std::vector<qc::Auction> auctions = {
        {qc::Date{2027, 1, 12}, qc::Eur::parse("80.00"), 1000},
        {qc::Date{2027, 1, 19}, qc::Eur::parse("83.00"), 1000},
    };
    const qc::CertificatePrice price = qc::price_in_force(auctions, qc::Date{2027, 1, 26});

    bool refused = false;
    try {
        (void)qc::required_holding(imports, qc::Date{2027, 13, 1});
    } catch (const qc::InvalidInput &) {
        refused = true;
    }

    std::printf("quant_cbam %s: holding %lld, price %s\n", qc::engine_version().c_str(),
                static_cast<long long>(holding), price.value.str().c_str());
    const bool ok = holding == 61 && price.value == qc::Eur::parse("83.00") && refused;
    if (!ok) std::printf("FAILED: expected holding 61, price 83.00 and a refused date\n");
    return ok ? 0 : 1;
}
