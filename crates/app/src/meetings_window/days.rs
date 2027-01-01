// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

//! Days and times as the Meetings window says them: "Today", "Fri 12 Dec", "10:02 AM".

use super::notes::{MONTH_NAMES, MONTHS, When};

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

impl When {
    /// By this PC's clock. Asked every second: never by starting a program, as on the Mac, whose `date` Windows has only
    /// where Git brought one, and there it held the whole app up for five seconds each time.
    #[cfg(windows)]
    pub fn now() -> Option<Self> {
        // SAFETY: takes nothing, and gives back plain numbers
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        Some(Self {
            year: t.wYear.into(),
            month: t.wMonth.into(),
            day: t.wDay.into(),
            hour: t.wHour.into(),
            minute: t.wMinute.into(),
        })
    }

    /// By this Mac's clock.
    #[cfg(not(windows))]
    pub fn now() -> Option<Self> {
        let out = std::process::Command::new("date").arg("+Meeting %Y-%m-%d %H.%M").output().ok()?;
        Self::from_name(String::from_utf8(out.stdout).ok()?.trim())
    }

    /// From minutes since 1970.
    pub fn from_minutes(minutes: i64) -> Self {
        // the civil date of a day, after Howard Hinnant's algorithm
        let (days, minute) = (minutes.div_euclid(1_440) + 719_468, minutes.rem_euclid(1_440) as u32);
        let era = days.div_euclid(146_097);
        let doe = days.rem_euclid(146_097);
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = yoe + era * 400 + i64::from(month <= 2);
        Self { year, month, day: (doy - (153 * mp + 2) / 5 + 1) as u32, hour: minute / 60, minute: minute % 60 }
    }

    pub fn next_minute(self) -> Self {
        Self::from_minutes(self.minutes() + 1)
    }

    /// Days since 1970.
    fn days(self) -> i64 {
        self.minutes().div_euclid(1_440)
    }

    /// 0 is Sunday.
    fn weekday(self) -> usize {
        (self.days() + 4).rem_euclid(7) as usize
    }

    fn near(self, today: Option<Self>) -> Option<&'static str> {
        match today?.days() - self.days() {
            0 => Some("Today"),
            -1 => Some("Tomorrow"),
            1 => Some("Yesterday"),
            _ => None,
        }
    }

    /// "Today", "Friday 12 December", "Friday 12 December 2025".
    pub fn day_name(self, today: Option<Self>) -> String {
        if let Some(near) = self.near(today) {
            return near.into();
        }
        let day = format!("{} {} {}", WEEKDAYS[self.weekday()], self.day, MONTH_NAMES[self.month as usize - 1]);
        if today.is_none_or(|today| today.year != self.year) { format!("{day} {}", self.year) } else { day }
    }

    /// "Friday 12 December"
    pub fn date(self) -> String {
        format!("{} {} {}", WEEKDAYS[self.weekday()], self.day, MONTH_NAMES[self.month as usize - 1])
    }

    /// "Today", "Fri 12 Dec", "12 Dec 2025".
    pub fn short_day(self, today: Option<Self>) -> String {
        if let Some(near) = self.near(today) {
            return near.into();
        }
        let month = MONTHS[self.month as usize - 1];
        if today.is_none_or(|today| today.year != self.year) {
            format!("{} {month} {}", self.day, self.year)
        } else {
            format!("{} {} {month}", &WEEKDAYS[self.weekday()][..3], self.day)
        }
    }

    /// "10:02 AM"
    pub fn clock(self) -> String {
        let hour = if self.hour.is_multiple_of(12) { 12 } else { self.hour % 12 };
        format!("{hour}:{:02} {}", self.minute, if self.hour < 12 { "AM" } else { "PM" })
    }

    /// "3:00 – 3:30 PM", "11:30 AM – 12:15 PM"
    pub fn clock_until(self, end: Self) -> String {
        let (from, to) = (self.clock(), end.clock());
        match (self.hour < 12) == (end.hour < 12) && self.days() == end.days() {
            true => format!("{} – {to}", &from[..from.len() - 3]),
            false => format!("{from} – {to}"),
        }
    }

    /// "This week", "Last week", then by month. Weeks start on Monday.
    pub fn week_name(self, today: Option<Self>) -> String {
        let week = |when: Self| (when.days() + 3).div_euclid(7);
        match today.map(|today| (week(today) - week(self), today.year)) {
            Some((..=0, _)) => "This week".into(),
            Some((1, _)) => "Last week".into(),
            Some((_, year)) if year == self.year => MONTH_NAMES[self.month as usize - 1].into(),
            _ => format!("{} {}", MONTH_NAMES[self.month as usize - 1], self.year),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str) -> When {
        When::from_name(&format!("Meeting {name}")).expect("a date")
    }

    #[test]
    fn days_are_said_as_people_say_them() {
        let today = Some(at("2026-12-16 10.30"));
        let said = |name| (at(name).day_name(today), at(name).short_day(today), at(name).week_name(today));
        let all = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        assert_eq!(said("2026-12-16 23.59"), all("Today", "Today", "This week"));
        assert_eq!(said("2026-12-15 00.00"), all("Yesterday", "Yesterday", "This week"));
        assert_eq!(said("2026-12-14 09.00"), all("Monday 14 December", "Mon 14 Dec", "This week"));
        assert_eq!(said("2026-12-13 09.00"), all("Sunday 13 December", "Sun 13 Dec", "Last week"));
        assert_eq!(said("2026-12-06 09.00"), all("Sunday 6 December", "Sun 6 Dec", "December"));
        assert_eq!(said("2025-12-31 09.00"), all("Wednesday 31 December 2025", "31 Dec 2025", "December 2025"));
        assert_eq!(said("2026-12-17 09.00").1, "Tomorrow");
        let until = |from, to| at(&format!("2026-12-16 {from}")).clock_until(at(&format!("2026-12-{to}")));
        assert_eq!(until("15.00", "16 15.30"), "3:00 – 3:30 PM");
        assert_eq!(until("11.30", "16 12.15"), "11:30 AM – 12:15 PM");
        assert_eq!(until("23.30", "17 00.30"), "11:30 PM – 12:30 AM");
        let clocks = ["00.05", "09.15", "12.00", "16.30"].map(|time| at(&format!("2026-12-16 {time}")).clock());
        assert_eq!(clocks, ["12:05 AM", "9:15 AM", "12:00 PM", "4:30 PM"]);
    }

    #[test]
    fn minutes_and_back() {
        for name in ["1970-01-01 00.00", "2024-02-29 23.59", "2026-03-01 00.01", "2026-12-16 10.30"] {
            assert_eq!(When::from_minutes(at(name).minutes()), at(name));
        }
    }
}
