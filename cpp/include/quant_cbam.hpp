// quant_cbam.hpp: the C++ interface of quant_cbam. Header-only, C++17, over quant_cbam.h.
//
// The same functions as the Python package, with the same rules and the same errors:
//
//   fixing                an observed period, with optional published prices
//   price_in_force        the certificate price payable on a day (Art. 20, 21)
//   required_holding      the 50% holding at a quarter end (Art. 22(2), 22(2a))
//   last_week_of_quarter  the last weekly decision that can buy before that check
//   surrender_due         what to surrender for a year, and by when (Art. 22(1))
//   repurchase_cap        how many certificates of a purchase year may be sold back (Art. 23)
//   holding_split         what becomes of a lot: surrendered, refundable or at risk
//   split_lots            the same for several lots, with the choice of lots named
//
// Money is Eur except Fixing, which preserves micros. Dates are quant_cbam::Date. Certificates are
// whole tonnes CO2e (int64_t), mass is kg (int64_t). Every function takes the date it answers
// for and never reads the clock. Errors are exceptions, one class per Python exception.
// Every function is reentrant and keeps no state; call it from any thread.
#ifndef QUANT_CBAM_HPP
#define QUANT_CBAM_HPP

#include "quant_cbam.h"

#include <array>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <exception>
#include <initializer_list>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <ostream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

#if __cplusplus >= 202002L || (defined(_MSVC_LANG) && _MSVC_LANG >= 202002L)
#include <chrono>
#include <compare>
#include <span>
#define QUANT_CBAM_CXX20 1
#endif

namespace quant_cbam {

// ---- errors ----------------------------------------------------------------------------

// Any refusal. what() is the sentence that says what to change. detail_json() is the engine's
// detail as JSON: it always has "code", "kind" and "message"; for a bad input row also
// "table", "row" (its position in what you passed) and "column".
class Error : public std::runtime_error {
public:
    Error(int code, std::string kind, const std::string &message, std::string json)
        : std::runtime_error(message), code_(code), kind_(std::move(kind)), json_(std::move(json)) {}

    // ETS_E_* status: 1 InvalidInput, 2 MissingAuction, 3 MissingFixing, 201 EngineError.
    int code() const noexcept { return code_; }
    // The class name, as Python names its exception: "InvalidInput", "MissingAuction", ...
    const std::string &kind() const noexcept { return kind_; }
    const std::string &detail_json() const noexcept { return json_; }

    // One detail as text ("" quotes removed), or nullopt when absent.
    std::optional<std::string> detail(std::string_view key) const {
        auto fields = parse_flat_json(json_);
        auto it = fields.find(std::string(key));
        if (it == fields.end()) return std::nullopt;
        return it->second;
    }
    // The input table of a bad row: "auctions", "imports", "holidays" or "no_auction_weeks".
    std::optional<std::string> table() const { return detail("table"); }
    // The row's position in the table you passed, from 0.
    std::optional<std::int64_t> row() const {
        auto r = detail("row");
        if (!r) return std::nullopt;
        return std::stoll(*r);
    }
    // The field of the bad row, named as in this header ("clearing_price", "volume", "date", ...).
    std::optional<std::string> column() const { return detail("column"); }

    // A flat JSON object as key -> value text. Strings are unescaped; other values are kept as
    // written. Nested values are kept as their raw text. Public for tests.
    static std::map<std::string, std::string> parse_flat_json(std::string_view s) {
        std::map<std::string, std::string> out;
        std::size_t i = 0;
        auto ws = [&] { while (i < s.size() && (s[i] == ' ' || s[i] == '\n' || s[i] == '\t' || s[i] == '\r')) ++i; };
        auto str = [&](std::string &v) -> bool {
            if (i >= s.size() || s[i] != '"') return false;
            ++i;
            while (i < s.size() && s[i] != '"') {
                char c = s[i++];
                if (c != '\\') { v += c; continue; }
                if (i >= s.size()) return false;
                char e = s[i++];
                switch (e) {
                    case 'n': v += '\n'; break;
                    case 't': v += '\t'; break;
                    case 'r': v += '\r'; break;
                    case 'b': v += '\b'; break;
                    case 'f': v += '\f'; break;
                    case 'u': {
                        if (i + 4 > s.size()) return false;
                        unsigned cp = static_cast<unsigned>(std::stoul(std::string(s.substr(i, 4)), nullptr, 16));
                        i += 4;
                        if (cp >= 0xD800 && cp <= 0xDBFF && i + 6 <= s.size() && s[i] == '\\' && s[i + 1] == 'u') {
                            unsigned lo = static_cast<unsigned>(std::stoul(std::string(s.substr(i + 2, 4)), nullptr, 16));
                            i += 6;
                            cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                        }
                        if (cp < 0x80) v += static_cast<char>(cp);
                        else if (cp < 0x800) { v += static_cast<char>(0xC0 | (cp >> 6)); v += static_cast<char>(0x80 | (cp & 0x3F)); }
                        else if (cp < 0x10000) { v += static_cast<char>(0xE0 | (cp >> 12)); v += static_cast<char>(0x80 | ((cp >> 6) & 0x3F)); v += static_cast<char>(0x80 | (cp & 0x3F)); }
                        else { v += static_cast<char>(0xF0 | (cp >> 18)); v += static_cast<char>(0x80 | ((cp >> 12) & 0x3F)); v += static_cast<char>(0x80 | ((cp >> 6) & 0x3F)); v += static_cast<char>(0x80 | (cp & 0x3F)); }
                        break;
                    }
                    default: v += e;  // \" \\ \/
                }
            }
            if (i >= s.size()) return false;
            ++i;
            return true;
        };
        auto raw = [&](std::string &v) {
            int depth = 0;
            bool in_str = false;
            std::size_t start = i;
            for (; i < s.size(); ++i) {
                char c = s[i];
                if (in_str) { if (c == '\\') ++i; else if (c == '"') in_str = false; continue; }
                if (c == '"') in_str = true;
                else if (c == '{' || c == '[') ++depth;
                else if (c == '}' || c == ']') { if (depth == 0) break; --depth; }
                else if (c == ',' && depth == 0) break;
            }
            v.assign(s.substr(start, i - start));
            while (!v.empty() && (v.back() == ' ' || v.back() == '\n')) v.pop_back();
        };
        ws();
        if (i >= s.size() || s[i] != '{') return out;
        ++i;
        try {
            for (;;) {
                ws();
                std::string key, value;
                if (!str(key)) break;
                ws();
                if (i >= s.size() || s[i] != ':') break;
                ++i;
                ws();
                if (i < s.size() && s[i] == '"') { if (!str(value)) break; }
                else raw(value);
                out.emplace(std::move(key), std::move(value));
                ws();
                if (i < s.size() && s[i] == ',') { ++i; continue; }
                break;
            }
        } catch (const std::exception &) {
            // A malformed \u escape: keep what was read.
        }
        return out;
    }

private:
    int code_;
    std::string kind_;
    std::string json_;
};

// The inputs cannot give an answer. Fix them; the message says how.
class InputError : public Error { using Error::Error; };
// An input is malformed or out of range.
class InvalidInput : public InputError { using InputError::InputError; };
// An auction dated before as_of has no price, or a week of the history has no auction.
// detail("week") and detail("week_start") name a missing week.
class MissingAuction : public InputError { using InputError::InputError; };
// No price is on sale on the day. reason() says why:
//   "holidays"               Commission holidays leave no working day: wait.
//   "before_weekly_pricing"  before 5 January 2027: wait.
//   "auctions_missing"       the auctions given start too late, or none has a price: fix your data.
class MissingFixing : public InputError {
public:
    using InputError::InputError;
    std::optional<std::string> reason() const { return detail("reason"); }
};
// An internal fault of the engine, or a library this header does not match. Please report it.
class EngineError : public Error { using Error::Error; };

namespace detail {

inline std::string json_escape(std::string_view s) {
    std::string out;
    for (char c : s) {
        switch (c) {
            case '"': out += "\\\""; break;
            case '\\': out += "\\\\"; break;
            case '\n': out += "\\n"; break;
            default: out += c;
        }
    }
    return out;
}

// Throws the class for `code` with `message` and a JSON detail.
[[noreturn]] inline void raise(int code, const std::string &message, const std::string &json) {
    switch (code) {
        case ETS_E_INVALID_INPUT: throw InvalidInput(code, "InvalidInput", message, json);
        case ETS_E_MISSING_AUCTION: throw MissingAuction(code, "MissingAuction", message, json);
        case ETS_E_MISSING_FIXING: throw MissingFixing(code, "MissingFixing", message, json);
        default:
            // An unknown code below 100 is an input error a newer library added.
            if (code > 0 && code < 100) throw InputError(code, "InputError", message, json);
            throw EngineError(code, "EngineError", message, json);
    }
}

// An InvalidInput raised here, before the engine is called, with the same detail fields.
[[noreturn]] inline void invalid(const std::string &message, std::string_view table = {},
                                 std::int64_t row = -1, std::string_view column = {}) {
    std::string json = "{\"code\":1,\"kind\":\"InvalidInput\",\"message\":\"" + json_escape(message) + "\"";
    if (!table.empty()) json += ",\"table\":\"" + json_escape(table) + "\"";
    if (row >= 0) json += ",\"row\":" + std::to_string(row);
    if (!column.empty()) json += ",\"column\":\"" + json_escape(column) + "\"";
    json += "}";
    raise(ETS_E_INVALID_INPUT, message, json);
}

inline std::string flat_json(const std::map<std::string, std::string> &fields);

// Replaces the "kind" and "message" of a canonical JSON object (and a column name).
inline std::string rewrite_json(const std::string &json, const std::string &message,
                                const std::string &from_column, const std::string &to_column) {
    auto fields = Error::parse_flat_json(json);
    if (!from_column.empty() && fields.count("column") && fields["column"] == from_column)
        fields["column"] = to_column;
    fields["message"] = message;
    return flat_json(fields);
}

// A flat JSON object from key -> value text; code, row and batch_index are written as numbers.
inline std::string flat_json(const std::map<std::string, std::string> &fields) {
    std::string out = "{";
    bool first = true;
    for (auto &kv : fields) {
        if (!first) out += ",";
        first = false;
        out += "\"" + json_escape(kv.first) + "\":";
        bool number = !kv.second.empty() &&
                      kv.second.find_first_not_of("-0123456789") == std::string::npos &&
                      (kv.first == "code" || kv.first == "row" || kv.first == "batch_index");
        out += number ? kv.second : "\"" + json_escape(kv.second) + "\"";
    }
    return out + "}";
}

inline void check_abi() {
    static const bool ok = [] {
        std::uint32_t have = ets_abi_version();
        return (have >> 16) == (ETS_ABI_VERSION >> 16) && (have & 0xFFFFu) >= (ETS_ABI_VERSION & 0xFFFFu);
    }();
    if (!ok) {
        std::string message = "libeuets_c has ABI version " + std::to_string(ets_abi_version() >> 16) + "." +
                              std::to_string(ets_abi_version() & 0xFFFFu) + " but quant_cbam.hpp needs " +
                              std::to_string(ETS_ABI_VERSION >> 16) + "." + std::to_string(ETS_ABI_VERSION & 0xFFFFu) +
                              " or a later minor version: link the library built from the same checkout.";
        raise(ETS_E_INTERNAL, message,
              "{\"code\":201,\"kind\":\"EngineError\",\"message\":\"" + json_escape(message) + "\"}");
    }
}

// The C struct's column names, as this header names them.
inline const char *cxx_column(const std::string &c) {
    if (c == "price_micros") return "clearing_price";
    if (c == "volume_t") return "volume";
    if (c == "platform") return "auction";
    return nullptr;
}

// The C struct holds 7 bytes of label. A longer label travels as "~" and six characters of its
// FNV-1a hash (36 bits), remembered so errors can show the label given (the Python package
// computes the same key).
struct LongLabels {
    std::mutex lock;
    std::unordered_map<std::string, std::string> labels;
};
inline LongLabels &long_labels() {
    static LongLabels table;
    return table;
}

inline std::string label_key(const std::string &label) {
    if (label.size() <= 7) return label;
    std::uint64_t h = UINT64_C(0xCBF29CE484222325);
    for (char c : label) h = (h ^ static_cast<unsigned char>(c)) * UINT64_C(0x100000001B3);
    static const char alphabet[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    std::string key = "~";
    for (int i = 0; i < 6; ++i) key += alphabet[(h >> (6 * i)) & 63];
    LongLabels &t = long_labels();
    std::lock_guard<std::mutex> guard(t.lock);
    if (t.labels.size() < 4096) t.labels.emplace(key, label);
    return key;
}

// `message` with each long label's key shown as the label given.
inline std::string label_text(std::string message) {
    LongLabels &t = long_labels();
    std::lock_guard<std::mutex> guard(t.lock);
    for (std::size_t at = message.find("\"~"); at != std::string::npos; at = message.find("\"~", at + 1)) {
        if (at + 9 > message.size() || message[at + 8] != '"') continue;
        auto it = t.labels.find(message.substr(at + 1, 7));
        if (it != t.labels.end()) message.replace(at + 1, 7, it->second);
    }
    return message;
}

// Throws the engine's last error for a failed status.
[[noreturn]] inline void raise_last(ets_status status) {
    std::string message = label_text(ets_last_error());
    std::string json = ets_last_error_json();
    auto fields = Error::parse_flat_json(json);
    json = rewrite_json(json, message, "", "");
    if (fields.count("column")) {
        if (const char *mine = cxx_column(fields["column"])) {
            json = rewrite_json(json, message, fields["column"], mine);
        }
    }
    raise(status, message, json);
}

inline void check(ets_status status) {
    if (status != ETS_OK) raise_last(status);
}

// The error `run` throws, as the strict call gives it for the query at `index` of a batch.
template <class Run>
std::exception_ptr refusal(std::size_t index, Run run) {
    try {
        run();
    } catch (const Error &e) {
        auto fields = Error::parse_flat_json(e.detail_json());
        fields["batch_index"] = std::to_string(index);
        try {
            raise(e.code(), e.what(), flat_json(fields));
        } catch (...) {
            return std::current_exception();
        }
    }
    try {
        raise(ETS_E_INTERNAL, "Query " + std::to_string(index) +
                                  " was refused in a batch but answered alone. Please report it.",
              "{}");
    } catch (...) {
        return std::current_exception();
    }
}

}  // namespace detail

// ---- values ----------------------------------------------------------------------------

// A calendar day. Date{2027, 4, 14} or Date::parse("2027-04-14"). Every function checks it before
// the engine runs and refuses, as InvalidInput, any day that is not a real one from 1000 to 9999.
struct Date {
    int year = 0;
    int month = 0;
    int day = 0;

    // "YYYY-MM-DD" (ISO 8601 calendar date). Throws InvalidInput for anything else.
    [[nodiscard]] static Date parse(std::string_view text) {
        auto bad = [&] { detail::invalid("a date must be written YYYY-MM-DD, such as 2027-04-14; got \"" + std::string(text) + "\""); };
        if (text.size() != 10 || text[4] != '-' || text[7] != '-') bad();
        auto num = [&](std::size_t from, std::size_t n) {
            int v = 0;
            for (std::size_t k = from; k < from + n; ++k) {
                if (text[k] < '0' || text[k] > '9') bad();
                v = v * 10 + (text[k] - '0');
            }
            return v;
        };
        Date d{num(0, 4), num(5, 2), num(8, 2)};
        if (!d.valid()) bad();
        return d;
    }
    // From the boundary's integer YYYYMMDD.
    [[nodiscard]] static constexpr Date from_ymd(std::int32_t ymd) noexcept { return Date{ymd / 10000, ymd / 100 % 100, ymd % 100}; }
    // The boundary's integer YYYYMMDD, or 0 if a field is out of range.
    [[nodiscard]] constexpr std::int32_t ymd() const noexcept {
        if (year < 0 || year > 9999 || month < 0 || month > 99 || day < 0 || day > 99) return 0;
        return year * 10000 + month * 100 + day;
    }
    // A real Gregorian day from 1000-01-01 to 9999-12-31.
    [[nodiscard]] constexpr bool valid() const noexcept {
        if (year < 1000 || year > 9999 || month < 1 || month > 12 || day < 1) return false;
        constexpr int days[] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
        bool leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        return day <= days[month - 1] + (month == 2 && leap ? 1 : 0);
    }
    // Days since 1970-01-01, as Arrow's Date32 and NumPy's datetime64[D] count them. Exact for
    // a valid() day; for any other it is defined but meaningless, saturated to the int32 range.
    [[nodiscard]] constexpr std::int32_t days() const noexcept {
        // 64-bit throughout: every int field fits, so no step can overflow.
        const std::int64_t y = std::int64_t{year} - (month <= 2 ? 1 : 0);
        const std::int64_t era = (y >= 0 ? y : y - 399) / 400;
        const std::int64_t yoe = y - era * 400;
        const std::int64_t doy = (153 * (std::int64_t{month} + (month > 2 ? -3 : 9)) + 2) / 5 + day - 1;
        const std::int64_t doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        const std::int64_t n = era * 146097 + doe - 719468;
        return n > INT32_MAX ? INT32_MAX : n < INT32_MIN ? INT32_MIN : static_cast<std::int32_t>(n);
    }
    // The day `days` after 1970-01-01. Every int32 has a day; years beyond 1000..9999 are not
    // valid() and the engine refuses them.
    [[nodiscard]] static constexpr Date from_days(std::int32_t days) noexcept {
        const std::int64_t z = std::int64_t{days} + 719468;
        const std::int64_t era = (z >= 0 ? z : z - 146096) / 146097;
        const std::int64_t doe = z - era * 146097;
        const std::int64_t yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        const std::int64_t doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        const std::int64_t mp = (5 * doy + 2) / 153;
        const std::int64_t d = doy - (153 * mp + 2) / 5 + 1;
        const std::int64_t m = mp < 10 ? mp + 3 : mp - 9;
        return Date{static_cast<int>(yoe + era * 400 + (m <= 2 ? 1 : 0)), static_cast<int>(m), static_cast<int>(d)};
    }
    // "YYYY-MM-DD".
    [[nodiscard]] std::string str() const {
        char buf[16];
        std::snprintf(buf, sizeof buf, "%04d-%02d-%02d", year, month, day);
        return buf;
    }

#ifdef QUANT_CBAM_CXX20
    constexpr Date(int y, int m, int d) noexcept : year(y), month(m), day(d) {}
    constexpr Date() noexcept = default;
    constexpr Date(std::chrono::year_month_day d) noexcept
        : year(int(d.year())), month(int(unsigned(d.month()))), day(int(unsigned(d.day()))) {}
    constexpr operator std::chrono::year_month_day() const noexcept {
        return std::chrono::year{year} / std::chrono::month{unsigned(month)} / std::chrono::day{unsigned(day)};
    }
    friend constexpr auto operator<=>(const Date &, const Date &) = default;
#endif
};

#ifndef QUANT_CBAM_CXX20
inline constexpr bool operator==(const Date &a, const Date &b) noexcept { return a.year == b.year && a.month == b.month && a.day == b.day; }
inline constexpr bool operator!=(const Date &a, const Date &b) noexcept { return !(a == b); }
inline constexpr bool operator<(const Date &a, const Date &b) noexcept { return a.ymd() < b.ymd(); }
inline constexpr bool operator>(const Date &a, const Date &b) noexcept { return b < a; }
inline constexpr bool operator<=(const Date &a, const Date &b) noexcept { return !(b < a); }
inline constexpr bool operator>=(const Date &a, const Date &b) noexcept { return !(a < b); }
#endif
inline std::ostream &operator<<(std::ostream &os, const Date &d) { return os << d.str(); }

// An exact amount of euros, in whole cents. Never floating point.
class Eur {
public:
    constexpr Eur() noexcept = default;
    [[nodiscard]] static constexpr Eur from_cents(std::int64_t cents) noexcept { return Eur(cents); }
    // Decimal text such as "80", "80.5" or "80.00". Throws InvalidInput for anything that is
    // not EUR in whole cents: more decimals, a sign, an exponent, spaces inside.
    [[nodiscard]] static Eur parse(std::string_view text) {
        auto bad = [&](const char *why) {
            detail::invalid("\"" + std::string(text) + "\" is not EUR in whole cents: " + why);
        };
        while (!text.empty() && (text.front() == ' ' || text.front() == '\t')) text.remove_prefix(1);
        while (!text.empty() && (text.back() == ' ' || text.back() == '\t' || text.back() == '\r')) text.remove_suffix(1);
        if (text.empty()) bad("it is empty");
        std::int64_t whole = 0, frac = 0;
        std::size_t i = 0, digits = 0;
        for (; i < text.size() && text[i] != '.'; ++i) {
            if (text[i] < '0' || text[i] > '9') bad("write digits and at most one '.', such as 80.00");
            if (whole > (INT64_MAX / 100 - 9) / 10) bad("it is too large");
            whole = whole * 10 + (text[i] - '0');
            ++digits;
        }
        std::size_t decimals = 0;
        if (i < text.size()) {
            for (++i; i < text.size(); ++i, ++decimals) {
                if (text[i] < '0' || text[i] > '9') bad("write digits and at most one '.', such as 80.00");
                if (decimals >= 2) {
                    if (text[i] != '0') bad("it has a fraction of a cent");
                    continue;
                }
                frac = frac * 10 + (text[i] - '0');
            }
            if (decimals == 0 && digits == 0) bad("it has no digits");
        }
        if (digits == 0 && decimals == 0) bad("it has no digits");
        if (decimals == 1) frac *= 10;
        return Eur(whole * 100 + frac);
    }

    [[nodiscard]] constexpr std::int64_t cents() const noexcept { return cents_; }
    // For display or a model that wants a double. Not exact; never feed it back.
    [[nodiscard]] constexpr double to_double() const noexcept { return static_cast<double>(cents_) / 100.0; }
    // "83.00", "-1.50".
    [[nodiscard]] std::string str() const {
        std::uint64_t a = cents_ < 0 ? 0 - static_cast<std::uint64_t>(cents_) : static_cast<std::uint64_t>(cents_);
        std::string frac = std::to_string(a % 100);
        if (frac.size() < 2) frac.insert(0, "0");
        return (cents_ < 0 ? "-" : "") + std::to_string(a / 100) + "." + frac;
    }

    // Sums, differences and multiples of whole cents are exact. Past int64 (about 92 quadrillion
    // EUR) they throw std::overflow_error rather than wrap. There is no division: it would round.
    friend Eur operator+(Eur a, Eur b) { return Eur(checked(a.cents_, b.cents_, '+')); }
    friend Eur operator-(Eur a, Eur b) { return Eur(checked(a.cents_, b.cents_, '-')); }
    friend Eur operator-(Eur a) { return Eur(checked(0, a.cents_, '-')); }
    friend Eur operator*(Eur a, std::int64_t n) { return Eur(checked(a.cents_, n, '*')); }
    friend Eur operator*(std::int64_t n, Eur a) { return a * n; }
    Eur &operator+=(Eur b) { return *this = *this + b; }
    Eur &operator-=(Eur b) { return *this = *this - b; }
    Eur &operator*=(std::int64_t n) { return *this = *this * n; }

    friend constexpr bool operator==(Eur a, Eur b) noexcept { return a.cents_ == b.cents_; }

    friend constexpr bool operator!=(Eur a, Eur b) noexcept { return a.cents_ != b.cents_; }
    friend constexpr bool operator<(Eur a, Eur b) noexcept { return a.cents_ < b.cents_; }
    friend constexpr bool operator>(Eur a, Eur b) noexcept { return a.cents_ > b.cents_; }
    friend constexpr bool operator<=(Eur a, Eur b) noexcept { return a.cents_ <= b.cents_; }
    friend constexpr bool operator>=(Eur a, Eur b) noexcept { return a.cents_ >= b.cents_; }
    friend std::ostream &operator<<(std::ostream &os, Eur e) { return os << e.str(); }

private:
    // a op b, or std::overflow_error when the result is past int64.
    static std::int64_t checked(std::int64_t a, std::int64_t b, char op) {
        bool over = false;
        std::int64_t r = 0;
        if (op == '+') {
            over = (b > 0 && a > INT64_MAX - b) || (b < 0 && a < INT64_MIN - b);
            if (!over) r = a + b;
        } else if (op == '-') {
            over = (b < 0 && a > INT64_MAX + b) || (b > 0 && a < INT64_MIN + b);
            if (!over) r = a - b;
        } else if (a != 0 && b != 0) {
            if (a > 0) over = b > 0 ? a > INT64_MAX / b : b < INT64_MIN / a;
            else over = b > 0 ? a < INT64_MIN / b : b < INT64_MAX / a;
            if (!over) r = a * b;
        }
        if (over) throw std::overflow_error("quant_cbam::Eur: the amount is past int64 cents");
        return r;
    }
    constexpr explicit Eur(std::int64_t cents) noexcept : cents_(cents) {}

    std::int64_t cents_ = 0;
};

// Diagnose views saved from temporary containers where supported.
#if defined(__clang__)
#define QUANT_CBAM_BORROWED [[clang::lifetimebound]]
#elif defined(_MSC_VER) && _MSC_VER >= 1937
#define QUANT_CBAM_BORROWED [[msvc::lifetimebound]]
#else
#define QUANT_CBAM_BORROWED
#endif

// A read-only view of contiguous values for the duration of a call: a std::vector, a
// std::array, a C array, a braced list, a pointer and count, or (C++20) a std::span.
template <class T>
class View {
public:
    constexpr View() noexcept = default;
    constexpr View(const T *data, std::size_t size) noexcept : data_(data), size_(size) {}
    template <class A>
    View(const std::vector<T, A> &v QUANT_CBAM_BORROWED) noexcept : data_(v.data()), size_(v.size()) {}
    template <std::size_t N>
    constexpr View(const std::array<T, N> &a QUANT_CBAM_BORROWED) noexcept : data_(a.data()), size_(N) {}
    template <std::size_t N>
    constexpr View(const T (&a)[N]) noexcept : data_(a), size_(N) {}
    constexpr View(const std::initializer_list<T> &l QUANT_CBAM_BORROWED) noexcept
        : View(l.begin(), l.size()) {}
#ifdef QUANT_CBAM_CXX20
    template <std::size_t E>
    constexpr View(std::span<const T, E> s) noexcept : data_(s.data()), size_(s.size()) {}
    template <std::size_t E>
    constexpr View(std::span<T, E> s) noexcept : data_(s.data()), size_(s.size()) {}
#endif
    constexpr const T *data() const noexcept { return data_; }
    constexpr std::size_t size() const noexcept { return size_; }
    constexpr bool empty() const noexcept { return size_ == 0; }
    constexpr const T *begin() const noexcept { return data_; }
    constexpr const T *end() const noexcept { return data_ + size_; }
    constexpr const T &operator[](std::size_t i) const noexcept { return data_[i]; }

private:
    const T *data_ = nullptr;
    std::size_t size_ = 0;
};

#undef QUANT_CBAM_BORROWED

// ---- inputs ----------------------------------------------------------------------------

// One EU ETS auction. clearing_price: EUR per allowance in whole cents, or nullopt for an
// auction not held yet. volume: allowances auctioned. auction: any non-empty label, needed only
// to tell same-day auctions apart ("EU", "DE" or EEX's "Auction 4. Period CAP3 EU"). cancelled:
// the auction did not take place; give no price.
struct Auction {
    Date date;
    std::optional<Eur> clearing_price;
    std::int64_t volume = 0;
    std::string auction = "EU";
    bool cancelled = false;
    std::optional<Date> known_on = std::nullopt;
};

// One import of CBAM goods. certificates: what the import counts for under Article 22(2), its
// embedded emissions after any free allocation, in whole certificates (formerly holding_base).
// Leave out electricity and hydrogen.
struct Import {
    Date date;
    std::int64_t mass_kg = 0;
    std::int64_t certificates = 0;
    std::optional<Date> known_on = std::nullopt;  // Reporting date. Required for forecasts.
};

// The calendar a price needs. holidays: Commission holidays; none is assumed.
// no_auction_weeks: the weeks with no auction scheduled, each named by any day in it; nullopt
// means the weeks holding 25 December and 1 January, and a list, even empty, replaces that.
struct Calendar {
    std::vector<Date> holidays;
    std::optional<std::vector<Date>> no_auction_weeks;
    bool as_if = false;  // Replay whole historical weeks for prices and payments only.
};

namespace detail {

// `d` as the boundary's YYYYMMDD, or InvalidInput saying, as a date, why it is not a day.
// `table` and `row` name a row of a list ("holidays", "auctions", ...); empty for an argument.
inline std::int32_t checked_ymd(const Date &d, const char *what, const char *table = "", std::size_t row = 0) {
    if (d.valid()) return d.ymd();
    std::string where = *table ? std::string(" (") + table + " row " + std::to_string(row) + ", " + what + ")" : "";
    invalid(std::string(what) + " must be a real day from 1000-01-01 to 9999-12-31; got " + d.str() + where, table,
            *table ? static_cast<std::int64_t>(row) : -1, what);
}

inline std::vector<std::int32_t> ymds(View<Date> days, const char *table) {
    std::vector<std::int32_t> out;
    out.reserve(days.size());
    for (std::size_t i = 0; i < days.size(); ++i) out.push_back(checked_ymd(days[i], "date", table, i));
    return out;
}


inline ets_auction to_c(const Auction &a, std::size_t row) {
    auto bad = [&](const std::string &m, const char *column) {
        detail::invalid(m + " (auctions row " + std::to_string(row) + ", " + column + ")", "auctions",
                        static_cast<std::int64_t>(row), column);
    };
    ets_auction c{};
    c.date = checked_ymd(a.date, "date", "auctions", row);
    if (a.cancelled && a.clearing_price) bad("a cancelled auction has no clearing_price", "clearing_price");
    if (a.clearing_price) {
        if (a.clearing_price->cents() <= 0)
            bad("clearing_price must be a positive EUR price; got " + a.clearing_price->str() +
                    ". Use std::nullopt for an auction not held yet, and cancelled = true for a cancelled one",
                "clearing_price");
        if (a.clearing_price->cents() >= INT64_C(100000000000000))
            bad("clearing_price " + a.clearing_price->str() + " is too large", "clearing_price");
        c.price_micros = a.clearing_price->cents() * 10000;
    }
    c.status = a.cancelled ? ETS_AUCTION_CANCELLED : ETS_AUCTION_INFER;
    c.volume_t = a.volume;
    if (a.auction.empty() || a.auction.find('\0') != std::string::npos)
        bad("the auction label must be non-empty text without NUL, such as \"EU\" or \"DE\"", "auction");
    std::string key = label_key(a.auction);
    std::memcpy(c.platform, key.data(), key.size());
    return c;
}

inline ets_import to_c(const Import &m, std::size_t row) {
    ets_import c{};
    c.date = checked_ymd(m.date, "date", "imports", row);
    c.mass_kg = m.mass_kg;
    c.certificates = m.certificates;
    return c;
}

inline std::string fixed(const char *s, std::size_t n) {
    std::size_t len = 0;
    while (len < n && s[len] != '\0') ++len;
    return std::string(s, len);
}

}  // namespace detail

// Auctions checked and converted once, to price many days without converting them again:
// the form to keep in a backtest. Copyable; immutable once built except by push_back.
class AuctionHistory {
public:
    AuctionHistory() = default;
    explicit AuctionHistory(View<Auction> auctions) {
        rows_.reserve(auctions.size());
        for (const Auction &a : auctions) push_back(a);
    }
    void push_back(const Auction &a) {
        auto row = detail::to_c(a, rows_.size());
        auto known = a.known_on ? detail::checked_ymd(*a.known_on, "known_on") : 0;
        if (known || !known_.empty()) {
            known_.resize(rows_.size());
            known_.push_back(known);
        }
        try { rows_.push_back(row); }
        catch (...) { if (!known_.empty()) known_.pop_back(); throw; }
    }
    const std::int32_t *disclosures() const noexcept { return known_.empty() ? nullptr : known_.data(); }
    void reserve(std::size_t n) { rows_.reserve(n); }
    std::size_t size() const noexcept { return rows_.size(); }
    const ets_auction *data() const noexcept { return rows_.data(); }

private:
    std::vector<ets_auction> rows_;
    std::vector<std::int32_t> known_;
};

// A declarant's imports, converted once so one Obligation can serve every weekly decision.
// required_holding counts every import it is given as known on the decision day, those dated
// after it within its quarter included: list only what you knew or forecast on that day. In a
// backtest, use holding_details (below), which counts each import only from its known_on, or
// build each week's Obligation from the imports booked by then; otherwise the result sees the
// quarter's real volume in advance.
class Obligation {
public:
    Obligation() = default;
    explicit Obligation(View<Import> imports) {
        rows_.reserve(imports.size());
        for (const Import &m : imports) push_back(m);
    }
    void push_back(const Import &m) { rows_.push_back(detail::to_c(m, rows_.size())); }
    void reserve(std::size_t n) { rows_.reserve(n); }
    std::size_t size() const noexcept { return rows_.size(); }
    const ets_import *data() const noexcept { return rows_.data(); }

private:
    std::vector<ets_import> rows_;
};

// ---- results ---------------------------------------------------------------------------

enum class FixingIndex : std::int32_t { cbam = ETS_INDEX_CBAM, auction = ETS_INDEX_AUCTION };

enum class FixingStatus : std::int32_t {
    computed = ETS_PRICE_COMPUTED,
    published = ETS_PRICE_PUBLISHED,
    carried = ETS_PRICE_CARRIED,
    partial = ETS_PRICE_PARTIAL,
    reconstructed = ETS_PRICE_RECONSTRUCTED
};

// Experimental, as FixingStatus is (docs/reference/stability.mdx).
inline const char *to_string(FixingStatus status) noexcept {
    switch (status) {
        case FixingStatus::computed: return "computed";
        case FixingStatus::published: return "published";
        case FixingStatus::carried: return "carried";
        case FixingStatus::partial: return "partial";
        case FixingStatus::reconstructed: return "reconstructed";
    }
    return "unknown";
}
inline std::ostream &operator<<(std::ostream &os, FixingStatus status) { return os << to_string(status); }

struct Published {
    std::string period;
    Eur price;
    Date published_on;
};

struct Fixing {
    std::string period;
    std::int64_t value_micros;
    FixingStatus status;
    bool complete;
    std::optional<std::string> carried_from;
    std::optional<std::int64_t> computed_cents;
    std::optional<std::int64_t> published_cents;

    [[nodiscard]] std::optional<std::int64_t> difference_cents() const noexcept {
        // Two nonnegative int64 amounts always have a representable difference.
        if (!computed_cents || !published_cents || *computed_cents < 0 || *published_cents < 0) return std::nullopt;
        return *published_cents - *computed_cents;
    }
};

namespace detail {
inline void copy_period(char (&dest)[16], std::string_view period, std::int64_t row = -1) {
    if (period.empty() || period.size() >= sizeof dest || period.find('\0') != std::string_view::npos)
        invalid("Give a period such as 2027-W14 in 1 to 15 ASCII characters without NUL.",
                row < 0 ? "" : "published", row, "period");
    std::memcpy(dest, period.data(), period.size());  // destination is zero-initialized
}
}  // namespace detail

// Observe a period through as_of. CBAM uses equally weighted rounded fixings
// for longer periods. Auction uses clearing prices weighted by volume.
[[nodiscard]] inline Fixing fixing(View<Auction> auctions, std::string_view period, Date as_of,
                                   bool partial = false, View<Published> published = {},
                                   FixingIndex index = FixingIndex::cbam) {
    detail::check_abi();
    ets_fixing_request request{};
    detail::copy_period(request.period, period);
    request.as_of = detail::checked_ymd(as_of, "as_of");
    request.index = static_cast<std::int32_t>(index);
    request.partial = partial ? 1 : 0;
    AuctionHistory history(auctions);
    std::vector<ets_published> releases(published.size());
    for (std::size_t i = 0; i < published.size(); ++i) {
        const Published &release = published[i];
        auto row = static_cast<std::int64_t>(i);
        detail::copy_period(releases[i].period, release.period, row);
        releases[i].published_on = detail::checked_ymd(release.published_on, "published_on", "published", i);
        auto cents = release.price.cents();
        if (cents <= 0 || cents >= INT64_C(100000000000000))
            detail::invalid("Give a positive published price below EUR 1 trillion.", "published", row, "price");
        releases[i].price_micros = cents * 10000;
    }
    ets_fixing_result out{};
    if (history.disclosures())
        detail::check(ets_fixing_known(history.disclosures(), history.data(), history.size(), releases.data(), releases.size(), &request, &out));
    else detail::check(ets_fixing(history.data(), history.size(), releases.data(), releases.size(), &request, &out));
    Fixing value{out.period, out.value_micros, static_cast<FixingStatus>(out.status), out.complete != 0,
                 std::nullopt, std::nullopt, std::nullopt};
    if (out.carried_from[0]) value.carried_from = out.carried_from;
    if (out.computed_cents >= 0) value.computed_cents = out.computed_cents;
    if (out.published_cents >= 0) value.published_cents = out.published_cents;
    return value;
}

struct Observation {
    std::string period;
    Date as_of;
};
[[nodiscard]] inline std::vector<Fixing> fixing(View<Auction> sales, View<Observation> observations,
                                               bool partial = false, View<Published> published = {},
                                               FixingIndex index = FixingIndex::cbam) {
    std::vector<Fixing> answers;
    answers.reserve(observations.size());
    for (const auto &o : observations) answers.push_back(fixing(sales, o.period, o.as_of, partial, published, index));
    return answers;
}

enum class PriceStatus : std::int32_t {
    computed = ETS_PRICE_COMPUTED,          // the week's volume-weighted auction average
    carried = ETS_PRICE_CARRIED,            // the week had no auctions: the last week's price
    reconstructed = ETS_PRICE_RECONSTRUCTED // carried from 2026 auctions, before weekly pricing
};

inline const char *to_string(PriceStatus s) noexcept {
    switch (s) {
        case PriceStatus::computed: return "computed";
        case PriceStatus::carried: return "carried";
        case PriceStatus::reconstructed: return "reconstructed";
    }
    return "unknown";
}
inline std::ostream &operator<<(std::ostream &os, PriceStatus s) { return os << to_string(s); }

// The price payable on a day. week: the ISO week whose price this is ("2027-W05"), week_start its
// first day. source_week and source_week_start: the auction week the value comes from, the same
// week when computed and an earlier one when carried.
struct CertificatePrice {
    // The article that sets it, for a log to cite; refusals cite it in detail_json() too.
    static constexpr std::string_view rule = "Article 21(1)";
    static constexpr std::string_view rule_url = "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:02023R0956-20251020#art_21";
    // The readings of open law it depends on: ids in docs/readings.mdx.
    static constexpr std::string_view readings = "R-1, R-2, R-3, R-4, R-5, R-6, R-8, R-9";
    Eur value;
    PriceStatus status = PriceStatus::computed;
    std::string week;
    Date week_start;
    std::string source_week;
    Date source_week_start;
    Date published_on;  // scheduled Commission publication for week
    // Inclusive. Both absent when the quote expires before 1 February 2027.
    std::optional<Date> on_sale_from;
    std::optional<Date> on_sale_until;
    Date next_change;  // next scheduled weekly quote, including a carry
    std::string_view mode = "live";
};

namespace detail {
inline CertificatePrice dated_price(const ets_certificate_price &out, std::int32_t as_of,
                                    const ets_prepared *book, const std::int32_t *closed, std::size_t count, bool as_if) {
    if (out.status != ETS_PRICE_COMPUTED && out.status != ETS_PRICE_CARRIED && out.status != ETS_PRICE_RECONSTRUCTED) {
        std::string message = "the engine returned price status " + std::to_string(out.status);
        detail::raise(ETS_E_INTERNAL, message,
                      "{\"code\":201,\"kind\":\"EngineError\",\"message\":\"" + detail::json_escape(message) + "\"}");
    }
    const ets_query query{as_if ? 9 : 1, as_of, 0, 0, 0, 0, -1};
    ets_quote_timing dates{};
    check(ets_price_timing(book, &query, 1, closed, count, &dates));
    const auto optional_day = [](std::int32_t day) -> std::optional<Date> {
        if (day == 0) return std::nullopt;
        return Date::from_ymd(day);
    };
    return CertificatePrice{Eur::from_cents(out.value_micros / 10000),
                            static_cast<PriceStatus>(out.status),
                            detail::fixed(out.week, sizeof out.week),
                            Date::from_ymd(out.week_start),
                            detail::fixed(out.source_week, sizeof out.source_week),
                            Date::from_ymd(out.source_week_start),
                            Date::from_ymd(dates.published_on),
                            optional_day(dates.on_sale_from),
                            optional_day(dates.on_sale_until),
                            Date::from_ymd(dates.next_change), as_if ? "as_if" : "live"};
}
}  // namespace detail

// What to surrender for one year's imports. certificates: 0 when not liable. deadline:
// 30 September of the next year. declared: certificates is the declared figure, false when it is
// the estimate from import certificates.
struct SurrenderDue {
    // The article that sets it, for a log to cite; refusals cite it in detail_json() too.
    static constexpr std::string_view rule = "Article 22(1)";
    static constexpr std::string_view rule_url = "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:02023R0956-20251020#art_22";
    // The readings of open law it depends on: ids in docs/readings.mdx.
    static constexpr std::string_view readings = "R-21, R-23, R-24";
    std::int64_t certificates = 0;
    Date deadline;
    bool liable = false;
    bool declared = false;
};

// What becomes of a lot: surrendered by surrender_by, refundable at the price paid if asked by
// sell_back_by, and at_risk, usable by a later surrender up to at_risk_until and cancelled
// without compensation on cancelled_on.
struct HoldingSplit {
    // The article that sets it, for a log to cite; refusals cite it in detail_json() too.
    static constexpr std::string_view rule = "Article 24(1)";
    static constexpr std::string_view rule_url = "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:02023R0956-20251020#art_24";
    // The readings of open law it depends on: ids in docs/readings.mdx.
    static constexpr std::string_view readings = "R-13, R-14, R-15, R-17, R-23, R-24";
    std::int64_t surrendered = 0;
    std::int64_t refundable = 0;
    std::int64_t at_risk = 0;
    Date surrender_by;
    Date sell_back_by;
    Date at_risk_until;
    Date cancelled_on;
};

// ---- the functions ---------------------------------------------------------------------

// The engine's version, such as "0.4.1".
[[nodiscard]] inline std::string engine_version() { return ets_engine_version(); }

// The CBAM certificate price payable on as_of, in EUR per certificate. as_of is the date of
// purchase: the day your payment clears. Auctions dated after as_of are ignored, so the whole
// history may be passed without look-ahead. Every week the price can come from must have an
// auction (held or cancelled) or be one of the calendar's no_auction_weeks.
// Throws MissingAuction, MissingFixing (see reason()) or InvalidInput.
namespace detail {
inline CertificatePrice disclosed_price(const AuctionHistory &, Date, const Calendar &);
}  // namespace detail
// Experimental, as AuctionHistory is (docs/reference/stability.mdx).
[[nodiscard]] inline CertificatePrice price_in_force(const AuctionHistory &auctions, Date as_of, const Calendar &calendar = {}) {
    if (auctions.disclosures()) return detail::disclosed_price(auctions, as_of, calendar);
    detail::check_abi();
    auto closed = detail::ymds(calendar.holidays, "holidays");
    std::vector<std::int32_t> quiet;
    if (calendar.no_auction_weeks) quiet = detail::ymds(*calendar.no_auction_weeks, "no_auction_weeks");
    static const std::int32_t none[1] = {0};
    const std::int32_t *quiet_ptr = calendar.no_auction_weeks ? (quiet.empty() ? none : quiet.data()) : nullptr;
    ets_certificate_price out{};
    const auto day = detail::checked_ymd(as_of, "as_of");
    ets_status s;
    if (calendar.as_if) {
        const ets_query request{9, day, 0, 0, 0, 0, -1};
        ets_answer answer{};
        s = ets_batch(&request, 1, nullptr, 0, auctions.data(), auctions.size(), closed.data(), closed.size(),
                      quiet_ptr, quiet.size(), &answer);
        out = answer.price;
    } else {
        s = ets_price_in_force(auctions.data(), auctions.size(), day, closed.data(), closed.size(),
                               quiet_ptr, quiet.size(), &out);
    }
    if (s != ETS_OK) {
        // The engine's sentence, worded for this header's names, as the Python package does.
        std::string message = ets_last_error();
        if (s == ETS_E_MISSING_AUCTION) {
            std::string json = ets_last_error_json();
            auto fields = Error::parse_flat_json(json);
            if (fields["column"] == "price_micros") {
                auto at = message.find("mark it cancelled");
                if (at != std::string::npos) message.replace(at, 17, "set cancelled = true");
            } else {
                message += " In C++: Auction{date, std::nullopt, volume, label, true} for a cancelled auction, or "
                           "Calendar::no_auction_weeks for a week with none scheduled.";
            }
            const char *mine = fields.count("column") ? detail::cxx_column(fields["column"]) : nullptr;
            detail::raise(s, message,
                          detail::rewrite_json(json, message, mine ? fields["column"] : "", mine ? mine : ""));
        }
        std::string json = ets_last_error_json();
        auto fields = Error::parse_flat_json(json);
        if (fields["table"] == "auctions" && fields["column"] == "date" &&
            message.find("same date") != std::string::npos) {
            for (auto [from, to] : {std::pair<std::string, std::string>{"platform (", "auction label ("},
                                    {"platform labels", "auction labels"}}) {
                auto at = message.find(from);
                if (at != std::string::npos) message.replace(at, from.size(), to);
            }
            message = detail::label_text(message) +
                      " Auctions without a label are labelled \"EU\"; label each by its auction, any length.";
            detail::raise(s, message, detail::rewrite_json(json, message, "", ""));
        }
        detail::raise_last(s);
    }
    return detail::dated_price(out, day, nullptr, closed.data(), closed.size(), calendar.as_if);
}

[[nodiscard]] inline CertificatePrice price_in_force(View<Auction> auctions, Date as_of, const Calendar &calendar = {}) {
    return price_in_force(AuctionHistory(auctions), as_of, calendar);
}

// Whole certificates to hold at the end of the quarter holding as_of: 50% of the import certificates
// of the year's imports to that quarter end, rounded up. Zero before 2027, while the year's
// mass is 50,000 kg or less, and in the quarter the threshold is first exceeded.
[[nodiscard]] inline std::int64_t required_holding(const Obligation &obligation, Date as_of) {
    detail::check_abi();
    std::int64_t out = 0;
    detail::check(ets_required_holding(obligation.data(), obligation.size(), detail::checked_ymd(as_of, "as_of"), &out));
    return out;
}
[[nodiscard]] inline std::int64_t required_holding(View<Import> imports, Date as_of) {
    return required_holding(Obligation(imports), as_of);
}

namespace detail {
inline std::int64_t calendar_query(ets_query q, View<Date> holidays) {
    check_abi();
    const auto closed = ymds(holidays, "holidays");
    ets_answer out{};
    check(ets_batch(&q, 1, nullptr, 0, nullptr, 0, closed.data(), closed.size(), nullptr, 0, &out));
    return out.quantity;
}
inline ets_query payment(Date placed, Date fill, bool as_if = false) {
    return {as_if ? 10 : 8, checked_ymd(placed, "placed_on"), 0, checked_ymd(fill, "fill_on"), 0, 0, -1};
}
}  // namespace detail

// Exclude the starting date. Zero leaves even a closed date unchanged.
[[nodiscard]] inline Date working_day(Date day, std::int64_t n, View<Date> holidays = {}) {
    const auto result = detail::calendar_query({7, detail::checked_ymd(day, "day"), 0, 0, n, 0, -1}, holidays);
    return Date::from_ymd(static_cast<std::int32_t>(result));
}

// C(2026) 8367 Art. 13(1). Both dates must be in the same strict sale window.
[[nodiscard]] inline bool order_valid(Date placed_on, Date fill_on, View<Date> holidays = {}, bool as_if = false) {
    return detail::calendar_query(detail::payment(placed_on, fill_on, as_if), holidays) != 0;
}
struct Explain {};
inline constexpr Explain explain{};
struct OrderValidity {
    bool order_valid;
    Date placed_on;
    Date fill_on;
    std::string_view mode = "live";
    std::optional<Date> last_valid_fill = std::nullopt;
    std::string_view reason = "";
    static constexpr std::string_view rule = "C(2026) 8367 Article 13(1)";
    static constexpr std::string_view rule_url = "https://data.consilium.europa.eu/doc/document/ST-16474-2026-INIT/en/pdf#page=20";
    // The readings of open law it depends on: ids in docs/readings.mdx.
    static constexpr std::string_view readings = "R-6, R-18";
};
namespace detail {
inline std::optional<Date> optional_day(std::int64_t n) {
    if (n == 0) return std::nullopt;
    return Date::from_ymd(static_cast<std::int32_t>(n));
}
inline OrderValidity validity(bool valid, Date placed, Date fill, bool replay, std::int64_t last) {
    return {valid, placed, fill, replay ? "as_if" : "live", optional_day(last),
            valid ? "valid" : last ? "outside_window" : "no_sale_window"};
}
}  // namespace detail
[[nodiscard]] inline OrderValidity order_valid(Date placed_on, Date fill_on, View<Date> holidays, Explain, bool as_if = false) {
    auto q = detail::payment(placed_on, fill_on, as_if);
    q.kind = as_if ? 14 : 11;
    return detail::validity(order_valid(placed_on, fill_on, holidays, as_if), placed_on, fill_on, as_if,
                            detail::calendar_query(q, holidays));
}

// Last weekly decision clearing by quarter end, each order placed on its first valid day
// under C(2026) 8367 Art. 13(1) when fill_lag is set (reading R-26).
[[nodiscard]] inline bool last_week_of_quarter(Date as_of, View<Date> holidays = {}, std::int64_t fill_lag = 0) {
    if (fill_lag != 0)
        return detail::calendar_query({3, detail::checked_ymd(as_of, "as_of"), 0, 0, fill_lag, 0, -1}, holidays) != 0;
    detail::check_abi();
    auto closed = detail::ymds(holidays, "holidays");
    std::int32_t out = 0;
    detail::check(ets_last_week_of_quarter(detail::checked_ymd(as_of, "as_of"), closed.data(), closed.size(), &out));
    return out != 0;
}
[[nodiscard]] inline bool last_week(Date as_of, std::int64_t fill_lag = 0, View<Date> holidays = {}) {
    return last_week_of_quarter(as_of, holidays, fill_lag);
}

namespace detail {
inline std::int64_t declared_figure(std::optional<std::int64_t> declared) {
    if (!declared) return -1;
    if (*declared < 0) invalid("declared must be from 0 to 2**63 - 1; got " + std::to_string(*declared));
    return *declared;
}
}  // namespace detail

// Whole certificates to surrender for the imports dated in year (2026 or later), and by when.
// declared: the verified embedded emissions declared for year, once you have them; without it
// the year's import certificates stand in as an estimate.
[[nodiscard]] inline SurrenderDue surrender_due(const Obligation &obligation, int year,
                                  std::optional<std::int64_t> declared = std::nullopt) {
    detail::check_abi();
    std::int64_t figure = detail::declared_figure(declared);
    struct ets_surrender_due out{};
    detail::check(ets_surrender_due(obligation.data(), obligation.size(), year, figure, &out));
    return SurrenderDue{out.certificates, Date::from_ymd(out.deadline), out.liable != 0, out.declared != 0};
}
[[nodiscard]] inline SurrenderDue surrender_due(View<Import> imports, int year, std::optional<std::int64_t> declared = std::nullopt) {
    return surrender_due(Obligation(imports), year, declared);
}

// How many of the `bought` certificates bought in year (2027 or later) may still be sold back
// on as_of, less the `repurchased` of that year already sold back.
// Not checked: whether a request can be made on as_of. It must be submitted by 31 October of a
// year in which certificates were surrendered (Art. 23(1)), after the previous year's surrender
// is complete. A cap on 15 November is how many could have been sold back, not a live request.
[[nodiscard]] inline std::int64_t repurchase_cap(const Obligation &obligation, int year, std::int64_t bought,
                                   std::int64_t repurchased, Date as_of) {
    detail::check_abi();
    std::int64_t out = 0;
    detail::check(ets_repurchase_cap(obligation.data(), obligation.size(), year, bought, repurchased, detail::checked_ymd(as_of, "as_of"), &out));
    return out;
}
[[nodiscard]] inline std::int64_t repurchase_cap(View<Import> imports, int year, std::int64_t bought, std::int64_t repurchased,
                                   Date as_of) {
    return repurchase_cap(Obligation(imports), year, bought, repurchased, as_of);
}

// What becomes of `quantity` certificates bought on `bought` for the imports of year (2027 or
// later). Pass the remaining quantity. Earlier sell-backs from this purchase year
// reduce the cap. Without them the refund is an upper bound for lots sharing a year.
[[nodiscard]] inline HoldingSplit holding_split(const Obligation &obligation, int year, std::int64_t quantity, Date bought,
                                  std::optional<std::int64_t> declared, std::int64_t repurchased) {
    detail::check_abi();
    std::int64_t figure = detail::declared_figure(declared);
    struct ets_holding_split out{};
    detail::check(ets_holding_split_with_repurchases(obligation.data(), obligation.size(), year, quantity,
                                                     detail::checked_ymd(bought, "bought"), figure, repurchased, &out));
    return HoldingSplit{out.surrendered,
                        out.refundable,
                        out.at_risk,
                        Date::from_ymd(out.surrender_by),
                        Date::from_ymd(out.sell_back_by),
                        Date::from_ymd(out.at_risk_until),
                        Date::from_ymd(out.cancelled_on)};
}
[[nodiscard]] inline HoldingSplit holding_split(View<Import> imports, int year, std::int64_t quantity, Date bought,
                                  std::optional<std::int64_t> declared, std::int64_t repurchased) {
    return holding_split(Obligation(imports), year, quantity, bought, declared, repurchased);
}

// Retain the original signatures for callers that take a function pointer.
[[nodiscard]] inline HoldingSplit holding_split(const Obligation &obligation, int year, std::int64_t quantity, Date bought,
                                  std::optional<std::int64_t> declared = std::nullopt) {
    return holding_split(obligation, year, quantity, bought, declared, 0);
}
[[nodiscard]] inline HoldingSplit holding_split(View<Import> imports, int year, std::int64_t quantity, Date bought,
                                  std::optional<std::int64_t> declared = std::nullopt) {
    return holding_split(imports, year, quantity, bought, declared, 0);
}

// Which lots are used first, for split_lots. The regulation does not say which lots the registry
// uses, so there is no default.
enum class LotChoice : std::int32_t {
    fifo = ETS_LOT_FIFO,                                  // oldest surrendered first; of the rest, oldest sold back first
    cheapest_surrendered = ETS_LOT_CHEAPEST_SURRENDERED,  // cheapest surrendered first; of the rest, dearest sold back first
};

// One purchase for split_lots. price: EUR paid per certificate; needed only for
// LotChoice::cheapest_surrendered.
struct Lot {
    Date bought;
    std::int64_t quantity = 0;
    std::optional<Eur> price = std::nullopt;
};

// What becomes of each of several lots bought for the imports of `year`: holding_split across
// lots, sharing one obligation and one sell-back cap per purchase year (account.md section 11).
// One HoldingSplit per lot, in the order given. Ties go to the earlier purchase, then the lot given first.
// Throws InvalidInput naming the lot's row and column.
[[nodiscard]] inline std::vector<HoldingSplit> split_lots(const Obligation &obligation, int year, View<Lot> lots,
                                                          LotChoice choice,
                                                          std::optional<std::int64_t> declared = std::nullopt) {
    detail::check_abi();
    std::int64_t figure = detail::declared_figure(declared);
    std::vector<ets_lot> rows;
    rows.reserve(lots.size());
    for (std::size_t i = 0; i < lots.size(); ++i) {
        const Lot &lot = lots[i];
        ets_lot c{};
        c.bought = detail::checked_ymd(lot.bought, "bought", "lots", i);
        c.quantity = lot.quantity;
        c.price_micros = -1;
        if (lot.price) {
            if (lot.price->cents() <= 0 || lot.price->cents() >= INT64_C(100000000000000))
                detail::invalid("price must be a positive EUR price; got " + lot.price->str() + " (lots row " +
                                    std::to_string(i) + ", price)",
                                "lots", static_cast<std::int64_t>(i), "price");
            c.price_micros = lot.price->cents() * 10000;
        }
        rows.push_back(c);
    }
    std::vector<struct ets_holding_split> out(rows.size());
    detail::check(ets_split_lots(obligation.data(), obligation.size(), year, rows.data(), rows.size(), figure,
                                 static_cast<std::int32_t>(choice), out.data()));
    std::vector<HoldingSplit> result;
    result.reserve(out.size());
    for (const auto &h : out)
        result.push_back(HoldingSplit{h.surrendered, h.refundable, h.at_risk, Date::from_ymd(h.surrender_by),
                                      Date::from_ymd(h.sell_back_by), Date::from_ymd(h.at_risk_until),
                                      Date::from_ymd(h.cancelled_on)});
    return result;
}
[[nodiscard]] inline std::vector<HoldingSplit> split_lots(View<Import> imports, int year, View<Lot> lots, LotChoice choice,
                                                          std::optional<std::int64_t> declared = std::nullopt) {
    return split_lots(Obligation(imports), year, lots, choice, declared);
}

// The holding on one day, and the figures behind it.
struct HoldingDetail {
    std::int64_t quantity = 0;      // certificates to hold at the quarter end
    std::uint64_t mass_kg = 0;      // the year's mass to that quarter end, as known on the day
    std::uint64_t prior_kg = 0;     // of which known before the quarter
    std::uint64_t certificates = 0; // the year's import certificates to that quarter end
    std::uint64_t threshold_kg = 0; // the mass threshold, 50,000 kg
    std::uint64_t percentage = 0;   // the share held, 50
    int first_year = 0;             // the first year of the quarterly check, 2027
};

// Columns for qc::holding_columns, read in place, with no copy: dates and known_on as days since
// 1970-01-01 (Arrow Date32, NumPy datetime64[D] as int32), mass in kg, whole import certificates.
// known_on may be null for actual imports (each known on its date), never for forecasts.
struct HoldingColumns {
    const std::int32_t *date = nullptr;
    const std::int32_t *known_on = nullptr;
    const std::int64_t *mass_kg = nullptr;
    const std::int64_t *certificates = nullptr;
    std::size_t size = 0;
};

// Flat update-major matrix of certificate counts. Both ends vectors contain
// cumulative row counts, including repeats for empty batches. Dates use Date32.
[[nodiscard]] inline std::vector<std::int64_t> holding_array(
    HoldingColumns actual, View<std::size_t> ends, View<std::int32_t> days,
    HoldingColumns forecast = {}, View<std::size_t> plan_ends = {}) {
    detail::check_abi();
    std::vector<std::size_t> empty;
    if (forecast.size == 0 && plan_ends.empty()) {
        empty.resize(ends.size());
        plan_ends = empty;
    }
    if (plan_ends.size() != ends.size()) detail::invalid("Pass one forecast end per import batch.");
    std::vector<std::int64_t> out;
    if (!days.empty() && ends.size() > out.max_size() / days.size()) detail::invalid("Too many holding results.");
    out.resize(ends.size() * days.size());
    detail::check(ets_holding_updates(actual.date, actual.known_on, actual.mass_kg, actual.certificates, actual.size,
                                      forecast.date, forecast.known_on, forecast.mass_kg, forecast.certificates,
                                      forecast.size, ends.data(), plan_ends.data(), ends.size(), days.data(),
                                      days.size(), out.data()));
    return out;
}

// The holding for many days from columns, in one pass over the imports: the fast path for
// a backtest over millions of rows. `days` are days since 1970-01-01. Throws InvalidInput naming
// the table ("imports" or "forecast"), row and column, or with detail("batch_index") for a day.
[[nodiscard]] inline std::vector<HoldingDetail> holding_columns(const HoldingColumns &imports, const HoldingColumns &forecast,
                                                  View<std::int32_t> days) {
    detail::check_abi();
    std::vector<ets_answer> out(days.size());
    detail::check(ets_holding_columns(imports.date, imports.known_on, imports.mass_kg, imports.certificates,
                                      imports.size, forecast.date, forecast.known_on, forecast.mass_kg,
                                      forecast.certificates, forecast.size, days.data(), days.size(), out.data()));
    std::vector<HoldingDetail> result;
    result.reserve(out.size());
    for (const ets_answer &a : out)
        result.push_back({a.quantity, a.mass_kg, a.prior_kg, a.certificates, a.threshold_kg, a.percentage, a.first_year});
    return result;
}

namespace detail {

struct Columns {
    std::vector<std::int32_t> date, known_on;
    std::vector<std::int64_t> mass_kg, certificates;
    HoldingColumns view() const {
        return {date.data(), known_on.empty() ? nullptr : known_on.data(), mass_kg.data(), certificates.data(),
                date.size()};
    }
};

inline std::int32_t epoch_day(const Date &d, const char *table, std::size_t row, const char *column) {
    if (!d.valid())
        invalid(std::string(column) + " must be a real day from 1000-01-01 to 9999-12-31; got " + d.str() + " (" +
                    table + " row " + std::to_string(row) + ", " + column + ")",
                table, static_cast<std::int64_t>(row), column);
    return d.days();
}

inline void append_columns(Columns &c, View<Import> rows, const char *table, bool forecast, bool known) {
    for (std::size_t i = 0; i < rows.size(); ++i) {
        const Import &m = rows[i];
        c.date.push_back(epoch_day(m.date, table, i, "date"));
        if (forecast && !m.known_on)
            invalid(std::string(table) + " row " + std::to_string(i) +
                        " needs known_on, the date the forecast was made",
                    table, static_cast<std::int64_t>(i), "known_on");
        if (known) c.known_on.push_back(epoch_day(m.known_on.value_or(m.date), table, i, "known_on"));
        c.mass_kg.push_back(m.mass_kg);
        c.certificates.push_back(m.certificates);
    }
}

inline Columns columns(View<Import> rows, const char *table, bool forecast) {
    Columns c;
    bool known = forecast;
    for (const Import &m : rows) known = known || m.known_on.has_value();
    append_columns(c, rows, table, forecast, known);
    return c;
}

inline std::vector<std::int32_t> query_days(View<Date> as_of) {
    std::vector<std::int32_t> days;
    days.reserve(as_of.size());
    for (std::size_t i = 0; i < as_of.size(); ++i) {
        if (!as_of[i].valid()) {
            std::string message = "as_of row " + std::to_string(i) +
                                  " must be a real day from 1000-01-01 to 9999-12-31; got " + as_of[i].str();
            raise(ETS_E_INVALID_INPUT, message,
                  "{\"batch_index\":" + std::to_string(i) + ",\"code\":1,\"column\":\"as_of\",\"kind\":\"InvalidInput\",\"message\":\"" +
                      json_escape(message) + "\"}");
        }
        days.push_back(as_of[i].days());
    }
    return days;
}

}  // namespace detail

// The holding on each day of `as_of`, with the figures behind it. Unlike required_holding, an
// import counts only from its known_on, and forecasts count only from theirs until their date:
// a backtest sees what was known on each day. Forecasts need known_on before their date.
[[nodiscard]] inline std::vector<HoldingDetail> holding_details(View<Import> imports, View<Date> as_of,
                                                  View<Import> forecast = {}) {
    auto days = detail::query_days(as_of);
    auto actual = detail::columns(imports, "imports", false);
    auto planned = detail::columns(forecast, "forecast", true);
    return holding_columns(actual.view(), planned.view(), days);
}

// Certificates to hold at the quarter end, on each day of `as_of`; see holding_details.
[[nodiscard]] inline std::vector<std::int64_t> holding(View<Import> imports, View<Date> as_of, View<Import> forecast = {}) {
    std::vector<std::int64_t> out;
    for (const HoldingDetail &d : holding_details(imports, as_of, forecast)) out.push_back(d.quantity);
    return out;
}

// Certificates to hold at the quarter end, on one day; see holding_details.
[[nodiscard]] inline std::int64_t holding(View<Import> imports, Date as_of, View<Import> forecast = {}) {
    return holding_details(imports, View<Date>(&as_of, 1), forecast).front().quantity;
}

// Many questions over the same tables in one call: the input is checked and converted once.
namespace detail {
// Keep caller-owned query columns immutable. Live books need no copy.
inline View<ets_query> replay_queries(View<ets_query> input, bool as_if, std::vector<ets_query> &scratch) {
    if (!as_if || input.empty()) return input;
    scratch.assign(input.begin(), input.end());
    for (auto &q : scratch) {
        if (q.kind == 1) q.kind = 9;
        if (q.kind == 8) q.kind = 10;
    }
    return scratch;
}
}  // namespace detail

template<class T> class Row;
namespace detail {
inline std::vector<ets_answer> dated_batch(View<ets_query>, View<ets_observation>, const AuctionHistory &, const Calendar &);
inline std::vector<Row<ets_answer>> dated_rows(View<ets_query>, View<ets_observation>, const AuctionHistory &, const Calendar &);
}  // namespace detail
// The queries and answers are the C structs of quant_cbam.h. On a refusal, nothing is
// returned and the error's detail("batch_index") names the query.
[[nodiscard]] inline std::vector<ets_answer> batch(View<ets_query> queries, View<ets_observation> observations,
                                     const AuctionHistory &auctions = {}, const Calendar &calendar = {}) {
    if (auctions.disclosures()) return detail::dated_batch(queries, observations, auctions, calendar);
    detail::check_abi();
    std::vector<ets_answer> out(queries.size());
    auto closed = detail::ymds(calendar.holidays, "holidays");
    std::vector<std::int32_t> quiet;
    if (calendar.no_auction_weeks) quiet = detail::ymds(*calendar.no_auction_weeks, "no_auction_weeks");
    static const std::int32_t none[1] = {0};
    const std::int32_t *quiet_ptr = calendar.no_auction_weeks ? (quiet.empty() ? none : quiet.data()) : nullptr;
    std::vector<ets_query> scratch;
    queries = detail::replay_queries(queries, calendar.as_if, scratch);
    detail::check(ets_batch(queries.data(), queries.size(), observations.data(), observations.size(), auctions.data(),
                            auctions.size(), closed.data(), closed.size(), quiet_ptr, quiet.size(), out.data()));
    return out;
}

// One row of a per-row batch: its answer, or the error the strict call throws for that row
// alone, with detail("batch_index") its position. A refused row does not stop the others.
template <class T>
class Row {
public:
    explicit Row(T value) : value_(std::move(value)) {}
    explicit Row(std::exception_ptr error) : error_(std::move(error)) {}

    bool ok() const noexcept { return value_.has_value(); }
    explicit operator bool() const noexcept { return ok(); }
    // The answer. Throws the row's error, typed as the strict call throws it, when refused.
    const T &value() const {
        if (!value_) std::rethrow_exception(error_);
        return *value_;
    }
    // The row's error to inspect (kind(), what(), detail("reason")), or nullopt when answered.
    std::optional<Error> error() const {
        if (!error_) return std::nullopt;
        try {
            std::rethrow_exception(error_);
        } catch (const Error &e) {
            return e;
        }
    }
    // The error to rethrow with its class (MissingFixing, ...), or null when answered.
    std::exception_ptr error_ptr() const noexcept { return error_; }

private:
    std::optional<T> value_;
    std::exception_ptr error_;
};

namespace detail {

// Per-row answers from a status array: a refused row is rerun alone, strictly, for its error.
template <class Rerun>
std::vector<Row<ets_answer>> rows(const std::vector<ets_answer> &answers, const std::vector<ets_status> &status,
                                  Rerun rerun) {
    std::vector<Row<ets_answer>> out;
    out.reserve(answers.size());
    for (std::size_t i = 0; i < answers.size(); ++i) {
        if (status[i] == ETS_OK) out.emplace_back(answers[i]);
        else out.emplace_back(refusal(i, [&] { rerun(i); }));
    }
    return out;
}

}  // namespace detail

// As batch, but each query is answered on its own: a refused query gets its error in its Row and
// the others their answers. Only a problem with the call or the tables throws.
[[nodiscard]] inline std::vector<Row<ets_answer>> batch_rows(View<ets_query> queries,
                                                             View<ets_observation> observations,
                                                             const AuctionHistory &auctions = {},
                                                             const Calendar &calendar = {}) {
    if (auctions.disclosures()) return detail::dated_rows(queries, observations, auctions, calendar);
    detail::check_abi();
    std::vector<ets_answer> out(queries.size());
    std::vector<ets_status> status(queries.size(), ETS_OK);
    auto closed = detail::ymds(calendar.holidays, "holidays");
    std::vector<std::int32_t> quiet;
    if (calendar.no_auction_weeks) quiet = detail::ymds(*calendar.no_auction_weeks, "no_auction_weeks");
    static const std::int32_t none[1] = {0};
    const std::int32_t *quiet_ptr = calendar.no_auction_weeks ? (quiet.empty() ? none : quiet.data()) : nullptr;
    std::vector<ets_query> scratch;
    queries = detail::replay_queries(queries, calendar.as_if, scratch);
    auto run = [&](const ets_query *q, std::size_t n, ets_answer *a, ets_status *s) {
        return s ? ets_batch_rows(q, n, observations.data(), observations.size(), auctions.data(), auctions.size(),
                                  closed.data(), closed.size(), quiet_ptr, quiet.size(), a, s)
                 : ets_batch(q, n, observations.data(), observations.size(), auctions.data(), auctions.size(),
                             closed.data(), closed.size(), quiet_ptr, quiet.size(), a);
    };
    detail::check(run(queries.data(), queries.size(), out.data(), status.data()));
    return detail::rows(out, status, [&](std::size_t i) {
        ets_answer one{};
        detail::check(run(queries.data() + i, 1, &one, nullptr));
    });
}

// Immutable Rust-owned snapshot. A copy shares the same book, and append returns
// a new one. Source columns need only live until preparation returns.
struct Decision {
    bool last_week;
    Date quarter_end;
    std::optional<Date> latest_decision;
    std::optional<Date> estimated_fill;
};

enum class Action { withdraw, import_goods, forecast, authorise, buy, declare, surrender, repurchase };
struct Event {
    Action action;
    Date date;
    std::int64_t record = 0;
    std::optional<Date> known_on = std::nullopt;
    std::int64_t quantity = 0;
    std::int64_t mass_kg = 0;
    std::int64_t lot = 0;
    int vintage = 0;
    int import_year = 0;
};
struct AccountStatement {
    std::uint64_t held, required, shortfall, due, surrendered, outstanding;
    std::uint64_t vintage_held, remaining_cap, eligible, cancelled, repurchased;
    std::string_view reason;
};

class Prepared {
    std::shared_ptr<ets_prepared> book_;
    bool as_if_;
    Prepared(ets_prepared *p, bool as_if) : book_(p, ets_prepared_free), as_if_(as_if) {}

    static Prepared build(const ets_prepared *parent, HoldingColumns actual, HoldingColumns plans,
                          const AuctionHistory &market, const Calendar &calendar) {
        detail::check_abi();
        auto closed = detail::ymds(calendar.holidays, "holidays");
        std::vector<std::int32_t> quiet;
        if (calendar.no_auction_weeks) quiet = detail::ymds(*calendar.no_auction_weeks, "no_auction_weeks");
        const std::int32_t empty = 0;
        auto pauses = calendar.no_auction_weeks ? (quiet.empty() ? &empty : quiet.data()) : nullptr;
        ets_prepared *out = nullptr;
        detail::check(ets_prepare(parent, actual.date, actual.known_on, actual.mass_kg, actual.certificates,
                                  actual.size, plans.date, plans.known_on, plans.mass_kg, plans.certificates,
                                  plans.size, market.data(), market.size(), closed.data(), closed.size(),
                                  pauses, quiet.size(), &out));
        Prepared first(out, calendar.as_if);
        if (!market.disclosures()) return first;
        ets_prepared *dated = nullptr;
        detail::check(ets_disclosures(out, market.disclosures(), market.size(), &dated));
        return Prepared(dated, calendar.as_if);
    }

    ets_answer one(ets_query q) const {
        ets_answer out{};
        detail::check(ets_prepared_query(book_.get(), &q, 1, &out));
        return out;
    }

    template <class Result, class Decode>
    std::vector<Result> series(View<Date> dates, ets_query q, Decode decode) const {
        std::vector<ets_query> queries(dates.size(), q);
        for (std::size_t i = 0; i < dates.size(); ++i)
            queries[i].as_of = detail::checked_ymd(dates.data()[i], "as_of");
        const auto answers = batch(queries);
        std::vector<Result> out;
        out.reserve(answers.size());
        for (const auto &a : answers) out.push_back(decode(a));
        return out;
    }

    template <class Result, class Decode>
    std::vector<Row<Result>> series_rows(View<Date> dates, ets_query q, Decode decode) const {
        std::vector<ets_query> queries(dates.size(), q);
        for (std::size_t i = 0; i < dates.size(); ++i)
            queries[i].as_of = detail::checked_ymd(dates.data()[i], "as_of");
        std::vector<Row<Result>> out;
        out.reserve(queries.size());
        for (const auto &row : batch_rows(queries)) {
            if (row) out.emplace_back(decode(row.value()));
            else out.emplace_back(row.error_ptr());
        }
        return out;
    }

    static SurrenderDue due(const struct ets_surrender_due &a) {
        return {a.certificates, Date::from_ymd(a.deadline), a.liable != 0, a.declared != 0};
    }

    static HoldingSplit allocation(const struct ets_holding_split &a) {
        return {a.surrendered, a.refundable, a.at_risk, Date::from_ymd(a.surrender_by),
                Date::from_ymd(a.sell_back_by), Date::from_ymd(a.at_risk_until), Date::from_ymd(a.cancelled_on)};
    }

public:
    [[nodiscard]] static Prepared from_columns(HoldingColumns actual, HoldingColumns plans = {},
                                 const AuctionHistory &market = {}, const Calendar &calendar = {}) {
        return build(nullptr, actual, plans, market, calendar);
    }
    [[nodiscard]] Prepared with_history(View<Event> events) const {
        std::vector<ets_event> rows;
        rows.reserve(events.size());
        for (const auto &e : events) {
            const auto date = detail::checked_ymd(e.date, "date");
            if (e.action == Action::forecast && !e.known_on) detail::invalid("Forecasts require known_on.");
            const auto known = e.known_on ? detail::checked_ymd(*e.known_on, "known_on") : date;
            rows.push_back({static_cast<int>(e.action), date, known, e.import_year, e.vintage, 0,
                            e.record, e.lot, e.mass_kg, e.quantity});
        }
        ets_prepared *out = nullptr;
        detail::check(ets_history(book_.get(), rows.data(), rows.size(), &out));
        return Prepared(out, as_if_);
    }
    [[nodiscard]] AccountStatement account(Date as_of, int import_year, int vintage) const {
        ets_balance b{};
        detail::check(ets_statement(book_.get(), detail::checked_ymd(as_of, "as_of"), import_year, vintage, &b));
        static constexpr std::string_view reasons[] = {"available","closed","no_inventory","cap_exhausted","surrender_pending"};
        return {b.held, b.required, b.shortfall, b.due, b.surrendered, b.outstanding, b.vintage_held,
                b.remaining_cap, b.eligible, b.cancelled, b.repurchased, b.reason < 5 ? reasons[b.reason] : "unknown"};
    }
    [[nodiscard]] Decision last_week(Date date, std::int64_t lag, Explain) const {
        const auto day = detail::checked_ymd(date, "as_of");
        const auto flag = last_week(date, lag);
        auto get = [&](int kind) { return one({kind, day, 0, 0, lag, 0, -1}).quantity; };
        std::optional<Date> fill;
        try { fill = working_day(date, lag); } catch (const InvalidInput &) { /* Beyond supported calendar. */ }
        return {flag, Date::from_ymd(static_cast<std::int32_t>(get(13))), detail::optional_day(get(12)), fill};
    }
    [[nodiscard]] Prepared append_columns(HoldingColumns actual, HoldingColumns plans = {}) const {
        return build(book_.get(), actual, plans, {}, Calendar{{}, std::nullopt, as_if_});
    }
    [[nodiscard]] Prepared append(View<Import> imports, View<Import> forecast = {}) const {
        auto actual = detail::columns(imports, "imports", false);
        auto plans = detail::columns(forecast, "forecast", true);
        return append_columns(actual.view(), plans.view());
    }
    // Signed days since 1970-01-01 in, contiguous whole certificate counts out.
    [[nodiscard]] std::vector<std::int64_t> holding_array(View<std::int32_t> dates) const {
        std::vector<std::int64_t> out(dates.size());
        if (!dates.empty())
            detail::check(ets_prepared_holding(book_.get(), dates.data(), dates.size(), out.data()));
        return out;
    }
    [[nodiscard]] std::vector<std::int64_t> holding(View<Date> dates) const {
        return holding_array(detail::query_days(dates));
    }
    [[nodiscard]] std::int64_t holding(Date date) const {
        const auto day = detail::epoch_day(date, "as_of", 0, "date");
        std::int64_t out = 0;
        detail::check(ets_prepared_holding(book_.get(), &day, 1, &out));
        return out;
    }
    [[nodiscard]] std::vector<ets_answer> batch(View<ets_query> queries) const {
        std::vector<ets_answer> out(queries.size());
        std::vector<ets_query> scratch;
        queries = detail::replay_queries(queries, as_if_, scratch);
        if (!queries.empty())
            detail::check(ets_prepared_query(book_.get(), queries.data(), queries.size(), out.data()));
        return out;
    }
    // As batch, but each query is answered on its own: a refused query gets its error in its Row.
    [[nodiscard]] std::vector<Row<ets_answer>> batch_rows(View<ets_query> queries) const {
        std::vector<ets_answer> out(queries.size());
        std::vector<ets_query> scratch;
        queries = detail::replay_queries(queries, as_if_, scratch);
        std::vector<ets_status> status(queries.size(), ETS_OK);
        if (!queries.empty())
            detail::check(ets_prepared_query_rows(book_.get(), queries.data(), queries.size(), out.data(),
                                                  status.data()));
        return detail::rows(out, status, [&](std::size_t i) { one(queries.data()[i]); });
    }
    // Per-row versions of the arrays below: a date with no answer gets its error in its Row.
    [[nodiscard]] std::vector<Row<std::int64_t>> price_rows(View<Date> dates) const {
        return series_rows<std::int64_t>(dates, {1, 0, 0, 0, 0, 0, -1},
                                         [](const ets_answer &a) { return a.price.value_micros / 10000; });
    }
    [[nodiscard]] std::vector<Row<bool>> last_week_rows(View<Date> dates) const {
        return series_rows<bool>(dates, {3, 0, 0, 0, 0, 0, -1}, [](const ets_answer &a) { return a.quantity != 0; });
    }
    [[nodiscard]] std::vector<Row<SurrenderDue>> surrender_rows(int year, View<Date> dates,
                                                                std::optional<std::int64_t> declared = std::nullopt) const {
        return series_rows<SurrenderDue>(dates, {4, 0, year, 0, 0, 0, detail::declared_figure(declared)},
                                         [](const ets_answer &a) { return due(a.due); });
    }
    [[nodiscard]] std::vector<Row<std::int64_t>> repurchase_rows(int year, std::int64_t purchased, View<Date> dates,
                                                                 std::int64_t repurchased = 0) const {
        return series_rows<std::int64_t>(dates, {5, 0, year, 0, purchased, repurchased, -1},
                                         [](const ets_answer &a) { return a.quantity; });
    }
    [[nodiscard]] std::vector<Row<HoldingSplit>> split_rows(int year, std::int64_t quantity, Date purchased_on,
                                                            View<Date> dates,
                                                            std::optional<std::int64_t> declared = std::nullopt, std::int64_t repurchased = 0) const {
        return series_rows<HoldingSplit>(dates, {6, 0, year, detail::checked_ymd(purchased_on, "purchased_on"),
                                                 quantity, repurchased, detail::declared_figure(declared)},
                                         [](const ets_answer &a) { return allocation(a.split); });
    }
    // One native batch in caller order. Use bytes for contiguous flags (vector<bool> packs bits).
    // Exact euro cents per certificate.
    [[nodiscard]] std::vector<std::int64_t> price_array(View<Date> dates) const {
        return series<std::int64_t>(dates, {1, 0, 0, 0, 0, 0, -1},
                                    [](const ets_answer &a) { return a.price.value_micros / 10000; });
    }
    [[nodiscard]] std::vector<std::uint8_t> last_week_array(View<Date> dates, std::int64_t fill_lag = 0) const {
        return series<std::uint8_t>(dates, {3, 0, 0, 0, fill_lag, 0, -1},
                                    [](const ets_answer &a) { return static_cast<std::uint8_t>(a.quantity); });
    }
    [[nodiscard]] std::vector<SurrenderDue> surrender_array(int year, View<Date> dates,
                            std::optional<std::int64_t> declared = std::nullopt) const {
        return series<SurrenderDue>(dates, {4, 0, year, 0, 0, 0, detail::declared_figure(declared)},
                                    [](const ets_answer &a) { return due(a.due); });
    }
    [[nodiscard]] std::vector<std::int64_t> repurchase_array(int year, std::int64_t purchased,
                            View<Date> dates, std::int64_t repurchased = 0) const {
        return series<std::int64_t>(dates, {5, 0, year, 0, purchased, repurchased, -1},
                                    [](const ets_answer &a) { return a.quantity; });
    }
    [[nodiscard]] std::vector<HoldingSplit> split_array(int year, std::int64_t quantity, Date purchased_on,
                            View<Date> dates, std::optional<std::int64_t> declared = std::nullopt, std::int64_t repurchased = 0) const {
        return series<HoldingSplit>(dates, {6, 0, year, detail::checked_ymd(purchased_on, "purchased_on"),
                                            quantity, repurchased, detail::declared_figure(declared)},
                                    [](const ets_answer &a) { return allocation(a.split); });
    }
    [[nodiscard]] CertificatePrice price(Date date) const {
        const auto day = detail::checked_ymd(date, "as_of");
        const auto a = one({as_if_ ? 9 : 1, day, 0, 0, 0, 0, -1});
        return detail::dated_price(a.price, day, book_.get(), nullptr, 0, as_if_);
    }
    [[nodiscard]] Date working_day(Date day, std::int64_t n) const {
        const auto a = one({7, detail::checked_ymd(day, "day"), 0, 0, n, 0, -1});
        return Date::from_ymd(static_cast<std::int32_t>(a.quantity));
    }
    [[nodiscard]] bool order_valid(Date placed_on, Date fill_on) const {
        return one(detail::payment(placed_on, fill_on, as_if_)).quantity != 0;
    }
    [[nodiscard]] OrderValidity order_valid(Date placed_on, Date fill_on, Explain) const {
        auto q = detail::payment(placed_on, fill_on, as_if_);
        q.kind = as_if_ ? 14 : 11;
        return detail::validity(order_valid(placed_on, fill_on), placed_on, fill_on, as_if_, one(q).quantity);
    }
    [[nodiscard]] bool last_week(Date date, std::int64_t fill_lag = 0) const {
        return one({3, detail::checked_ymd(date, "as_of"), 0, 0, fill_lag, 0, -1}).quantity != 0;
    }
    [[nodiscard]] SurrenderDue surrender(int year, std::optional<std::int64_t> declared = std::nullopt,
                           std::optional<Date> as_of = std::nullopt) const {
        auto a = one({4, as_of ? detail::checked_ymd(*as_of, "as_of") : 0, year, 0, 0, 0, detail::declared_figure(declared)}).due;
        return due(a);
    }
    [[nodiscard]] std::int64_t repurchase(int year, std::int64_t purchased, Date as_of, std::int64_t repurchased = 0) const {
        return one({5, detail::checked_ymd(as_of, "as_of"), year, 0, purchased, repurchased, -1}).quantity;
    }
    [[nodiscard]] HoldingSplit split(int year, std::int64_t quantity, Date purchased_on,
                       std::optional<std::int64_t> declared = std::nullopt,
                       std::optional<Date> as_of = std::nullopt, std::int64_t repurchased = 0) const {
        auto a = one({6, as_of ? detail::checked_ymd(*as_of, "as_of") : 0, year, detail::checked_ymd(purchased_on, "purchased_on"), quantity, repurchased,
                      detail::declared_figure(declared)}).split;
        return allocation(a);
    }
};

[[nodiscard]] inline Prepared prepare(View<Import> imports = {}, View<Import> forecast = {},
                        const AuctionHistory &market = {}, const Calendar &calendar = {}) {
    auto actual = detail::columns(imports, "imports", false);
    auto plans = detail::columns(forecast, "forecast", true);
    return Prepared::from_columns(actual.view(), plans.view(), market, calendar);
}

namespace detail {
inline Prepared dated_book(View<ets_observation> obs, const AuctionHistory &sales, const Calendar &calendar) {
    std::vector<Import> actual, planned;
    for (const auto &o : obs) {
        if (o.forecast != 0 && o.forecast != 1) invalid("forecast must be zero or one.");
        (o.forecast ? planned : actual).push_back({Date::from_ymd(o.row.date), o.row.mass_kg,
                                                  o.row.certificates, Date::from_ymd(o.known_on)});
    }
    return prepare(actual, planned, sales, calendar);
}
inline std::vector<ets_answer> dated_batch(View<ets_query> q, View<ets_observation> obs,
                                           const AuctionHistory &sales, const Calendar &calendar) {
    return dated_book(obs, sales, calendar).batch(q);
}
inline std::vector<Row<ets_answer>> dated_rows(View<ets_query> q, View<ets_observation> obs,
                                              const AuctionHistory &sales, const Calendar &calendar) {
    return dated_book(obs, sales, calendar).batch_rows(q);
}
inline CertificatePrice disclosed_price(const AuctionHistory &sales, Date day, const Calendar &calendar) {
    return prepare({}, {}, sales, calendar).price(day);
}
}  // namespace detail
[[nodiscard]] inline Decision last_week(Date day, std::int64_t lag, View<Date> holidays, Explain) {
    Calendar calendar;
    for (auto d : holidays) calendar.holidays.push_back(d);
    return prepare({}, {}, {}, calendar).last_week(day, lag, explain);
}

struct AccountEvent { std::string account_id; Event event; };
struct HoldingQuery { std::string account_id; Date as_of; };
class Portfolio {
    Prepared base_;
    std::map<std::string, Prepared> books_;
public:
    explicit Portfolio(Prepared base = prepare()) : base_(std::move(base)) {}
    [[nodiscard]] Portfolio append(View<AccountEvent> events) const {
        Portfolio child(*this);
        std::map<std::string, std::vector<Event>> grouped;
        for (const auto &e : events) {
            if (e.account_id.empty()) detail::invalid("Supply an account_id.");
            grouped[e.account_id].push_back(e.event);
        }
        for (const auto &group : grouped) {
            auto found = books_.find(group.first);
            const auto &prior = found == books_.end() ? base_ : found->second;
            child.books_.insert_or_assign(group.first, prior.with_history(group.second));
        }
        return child;
    }
    [[nodiscard]] Prepared for_account(const std::string &id) const {
        auto found = books_.find(id);
        if (found == books_.end()) {
            detail::raise(ETS_E_INVALID_INPUT, "Unknown account_id.",
                          detail::flat_json({{"code","1"}, {"kind","InvalidInput"}, {"message","Unknown account_id."},
                                             {"reason","unknown_account"}, {"account_id",id}, {"column","account_id"}}));
        }
        return found->second;
    }
    [[nodiscard]] std::vector<std::int64_t> holding(View<HoldingQuery> requests) const {
        std::vector<std::int64_t> results;
        results.reserve(requests.size());
        for (std::size_t i = 0; i < requests.size(); ++i) results.push_back(holding_at(requests[i], i));
        return results;
    }

    // Like Prepared::batch_rows, retain good answers around a refused row.
    [[nodiscard]] std::vector<Row<std::int64_t>> holding_rows(View<HoldingQuery> requests) const {
        std::vector<Row<std::int64_t>> results;
        results.reserve(requests.size());
        for (std::size_t i = 0; i < requests.size(); ++i) {
            try {
                results.emplace_back(holding_at(requests[i], i));
            } catch (const InputError &) {
                results.emplace_back(std::current_exception());
            }
        }
        return results;
    }

private:
    std::int64_t holding_at(const HoldingQuery &request, std::size_t i) const {
        try {
            return for_account(request.account_id).holding(request.as_of);
        } catch (const InputError &error) {
            auto fields = Error::parse_flat_json(error.detail_json());
            fields["batch_index"] = std::to_string(i);
            fields["account_id"] = request.account_id;
            detail::raise(error.code(), error.what(), detail::flat_json(fields));
        }
    }
};
[[nodiscard]] inline Portfolio prepare_accounts(View<AccountEvent> events, const AuctionHistory &market = {},
                                                const Calendar &calendar = {}) {
    return Portfolio(prepare({}, {}, market, calendar)).append(events);
}

// A sequence of batches is one declarant's history. Each batch contributes
// new rows once. Reuse both the calendar and the daily totals within the call.
// Deduce the outer vector so existing calls such as holding({}, day) stay unambiguous.
template <class Alloc>
[[nodiscard]] inline std::vector<std::vector<std::int64_t>> holding(
    const std::vector<std::vector<Import>, Alloc> &batches, View<Date> dates,
    View<std::vector<Import>> forecasts = {}) {
    if (!forecasts.empty() && forecasts.size() != batches.size())
        detail::invalid("Pass one forecast batch per import batch, using an empty batch for no new rows.");
    const auto days = detail::query_days(dates);
    detail::Columns actual, planned;
    std::vector<std::size_t> ends, plan_ends;
    for (std::size_t i = 0; i < batches.size(); ++i) {
        detail::append_columns(actual, batches[i], "imports", false, true);
        if (!forecasts.empty()) detail::append_columns(planned, forecasts[i], "forecast", true, true);
        ends.push_back(actual.date.size());
        plan_ends.push_back(planned.date.size());
    }
    const auto flat = holding_array(actual.view(), ends, days, planned.view(), plan_ends);
    std::vector<std::vector<std::int64_t>> reports(batches.size());
    if (!days.empty()) {
        const auto *row = flat.data();
        for (auto &report : reports) {
            report.assign(row, row + days.size());
            row += days.size();
        }
    }
    return reports;
}

template <class Alloc>
[[nodiscard]] inline std::vector<std::int64_t> holding(
    const std::vector<std::vector<Import>, Alloc> &batches, Date date,
    View<std::vector<Import>> forecasts = {}) {
    std::vector<std::int64_t> results;
    results.reserve(batches.size());
    for (const auto &report : holding(batches, View<Date>(&date, 1), forecasts))
        results.push_back(report.front());
    return results;
}

}  // namespace quant_cbam

#endif  // QUANT_CBAM_HPP
