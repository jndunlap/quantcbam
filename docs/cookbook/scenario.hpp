#pragma once
#include "quant_cbam.hpp"
#include <cstdint>
#include <optional>
#include <vector>

namespace scenario {
namespace qc = quant_cbam;

// Import date, net mass in kg, import certificates.
inline const std::vector<qc::Import> imports = {
    {{2027, 2, 1}, 60'000, 101},
    {{2027, 5, 1}, 10'000, 20},
    {{2027, 8, 1}, 5'000, 40},
    {{2027, 11, 1}, 8'000, 14},
};

// Auction date, clearing price in EUR, volume.
inline const std::vector<qc::Auction> auctions = {
    {{2027, 4, 6}, qc::Eur::parse("80.00"), 1000},
    {{2027, 4, 8}, qc::Eur::parse("84.00"), 3000},
    {{2027, 4, 13}, qc::Eur::parse("90.00"), 2000},
    {{2027, 4, 20}, std::nullopt, 2000, "EU", true},
    {{2027, 6, 15}, qc::Eur::parse("86.00"), 2000},
    {{2027, 6, 17}, qc::Eur::parse("88.00"), 2000},
    {{2027, 9, 14}, qc::Eur::parse("92.00"), 2000},
    {{2027, 9, 16}, qc::Eur::parse("94.00"), 2000},
    {{2027, 12, 6}, qc::Eur::parse("90.00"), 1000},
    {{2027, 12, 8}, qc::Eur::parse("91.00"), 1000},
    {{2027, 12, 13}, qc::Eur::parse("92.00"), 1000},
};

// Commission holidays in 2027 for staff in Brussels, Commission Decision C/2025/4102
// (OJ C, 24.7.2025): http://data.europa.eu/eli/C/2025/4102/oj
inline const std::vector<qc::Date> holidays = {
    {2027, 1, 1},   {2027, 3, 25},  {2027, 3, 26},  {2027, 3, 29},  {2027, 5, 6},   {2027, 5, 7},
    {2027, 5, 17},  {2027, 7, 21},  {2027, 11, 1},  {2027, 11, 2},  {2027, 12, 23}, {2027, 12, 24},
    {2027, 12, 27}, {2027, 12, 28}, {2027, 12, 29}, {2027, 12, 30}, {2027, 12, 31},
};
inline const qc::Calendar calendar{holidays, std::nullopt};
inline constexpr std::int64_t declared = 80;
}  // namespace scenario
