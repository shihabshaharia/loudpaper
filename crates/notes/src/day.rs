// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Calendar days, counted from 1 January 1970, for meeting dates and the dates in a question. No time zones: a
//! meeting's day is the local day written in its title, and today is the local day the caller gives.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(pub i64);

pub const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
pub const WEEKDAYS: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

impl Day {
    /// The day of a year, month (1 to 12) and day of the month; None when there is no such day.
    pub fn from_civil(y: i64, m: u32, d: u32) -> Option<Self> {
        if !(1..=12).contains(&m) || d < 1 || d > days_in(y, m) {
            return None;
        }
        Some(Self::civil(y, m as i64, d as i64))
    }

    /// Like from_civil, with a month or day past its end carried into the next (month 13 is next January).
    fn civil(y: i64, m: i64, d: i64) -> Self {
        let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
        // Howard Hinnant's days_from_civil
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        Self(era * 146_097 + doe - 719_468)
    }

    /// The first of a month, months past December carried into later years.
    pub fn month_start(y: i64, m: i64) -> Self {
        Self::civil(y, m, 1)
    }

    /// Year, month (1 to 12), day of the month.
    pub fn to_civil(self) -> (i64, u32, u32) {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (yoe + era * 400 + i64::from(m <= 2), m, d)
    }

    /// 0 for Sunday to 6 for Saturday.
    pub fn weekday(self) -> usize {
        (self.0 + 4).rem_euclid(7) as usize
    }

    pub fn plus(self, days: i64) -> Self {
        Self(self.0 + days)
    }
}

fn days_in(y: i64, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// "Tuesday, November 3, 2026", as Yogurt's prompts write a day.
impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (y, m, d) = self.to_civil();
        let cap = |s: &str| s[..1].to_uppercase() + &s[1..];
        write!(f, "{}, {} {d}, {y}", cap(WEEKDAYS[self.weekday()]), cap(MONTHS[m as usize - 1]))
    }
}

/// Today on this PC.
#[cfg(windows)]
pub fn today() -> Option<Day> {
    // year, month, day of the week, day, hour, minute, second, millisecond
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut [u16; 8]);
    }
    let mut time = [0; 8];
    // SAFETY: it fills in a SYSTEMTIME, which is eight u16
    unsafe { GetLocalTime(&mut time) };
    Day::from_civil(time[0].into(), time[1].into(), time[3].into())
}

/// Today on this Mac, as the app names its meetings (`date`), so both agree on the local day.
#[cfg(not(windows))]
pub fn today() -> Option<Day> {
    let out = std::process::Command::new("date").arg("+%Y-%m-%d").output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut parts = text.trim().split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    Day::from_civil(y, u32::try_from(m).ok()?, u32::try_from(d).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn today_is_within_a_day_of_the_clock() {
        let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 86_400;
        assert!((today().unwrap().0 - clock as i64).abs() <= 1);
    }

    #[test]
    fn days_go_to_dates_and_back() {
        assert_eq!(Day::from_civil(1970, 1, 1), Some(Day(0)));
        assert_eq!(Day(0).weekday(), 4, "a Thursday");
        let d = Day::from_civil(2026, 11, 3).unwrap();
        assert_eq!(d.to_civil(), (2026, 11, 3));
        assert_eq!(d.to_string(), "Tuesday, November 3, 2026");
        assert_eq!(Day::from_civil(2024, 2, 29).unwrap().plus(1).to_civil(), (2024, 3, 1));
        assert_eq!(Day::from_civil(2026, 2, 29), None);
        assert_eq!(Day::month_start(2026, 13), Day::from_civil(2027, 1, 1).unwrap());
        assert_eq!(Day::month_start(2026, 0), Day::from_civil(2025, 12, 1).unwrap());
    }
}
