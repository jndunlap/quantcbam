// Gregorian enumeration independent of the fixing calendar.
pub fn next_day(date: &str) -> String {
    let p = date
        .split('-')
        .map(|x| x.parse::<u32>().unwrap())
        .collect::<Vec<_>>();
    let (y, m, d) = (p[0], p[1], p[2]);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let len = match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let (y, m, d) = if d < len {
        (y, m, d + 1)
    } else if m < 12 {
        (y, m + 1, 1)
    } else {
        (y + 1, 1, 1)
    };
    format!("{y:04}-{m:02}-{d:02}")
}
