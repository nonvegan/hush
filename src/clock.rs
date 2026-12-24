//! The time as the user reads it: which day it was, and the time of day.

const DAY: i64 = 24 * 3600;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// 1970 began with a Thursday.
const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    /// Seconds to add to UTC.
    ahead: i64,
    /// `3:07 PM` in place of `15:07`.
    halves: bool,
}

impl Clock {
    /// The time zone and the clock from the settings of Windows. Elsewhere it is UTC.
    pub fn read() -> Self {
        #[cfg(all(windows, feature = "desktop"))]
        {
            use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
            // In minutes, summer time included, and negative east of Greenwich.
            let bias = LOCAL_MACHINE
                .open(r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation")
                .and_then(|key| key.get_u32("ActiveTimeBias"))
                .map_or(0, |bias| i64::from(bias.cast_signed()));
            let clock = CURRENT_USER.open(r"Control Panel\International").and_then(|key| key.get_string("iTime"));
            Self { ahead: -bias.clamp(-DAY / 60, DAY / 60) * 60, halves: clock.is_ok_and(|clock| clock == "0") }
        }
        #[cfg(all(test, not(windows)))]
        return Self::noon();
        #[cfg(not(any(test, all(windows, feature = "desktop"))))]
        Self::default()
    }

    /// It is noon for the tests, so that "today" means the same to them soon after midnight.
    #[cfg(all(test, not(windows)))]
    fn noon() -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        Self { ahead: DAY / 2 - now.rem_euclid(DAY), halves: false }
    }

    /// Which day it was, counted from 1970.
    pub fn day(self, at: u64) -> i64 {
        self.local(at).div_euclid(DAY)
    }

    /// `15:07`
    pub fn time(self, at: u64) -> String {
        let minutes = self.local(at).rem_euclid(DAY) / 60;
        let (hour, minute) = (minutes / 60, minutes % 60);
        if !self.halves {
            return format!("{hour}:{minute:02}");
        }
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
    }

    fn local(self, at: u64) -> i64 {
        i64::try_from(at).unwrap_or(0).saturating_add(self.ahead)
    }
}

/// `Today`, `Yesterday`, then `Mon, Dec 21`.
pub fn name(day: i64, today: i64) -> String {
    match today - day {
        ..=0 => return "Today".into(),
        1 => return "Yesterday".into(),
        _ => {}
    }
    // Years begin in March here, so that a leap day comes last.
    let since = day + 719_468;
    let day_of_era = since.rem_euclid(146_097);
    let year = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let rest = day_of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let date = rest - (153 * month + 2) / 5 + 1;
    format!("{}, {} {date}", WEEKDAYS[day.rem_euclid(7) as usize], MONTHS[((month + 2) % 12) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-23T23:30:00Z
    const LATE: u64 = 1_798_068_600;

    #[test]
    fn a_day_ends_where_the_user_is() {
        let clock = |hours: i64| Clock { ahead: hours * 3600, halves: false };
        assert_eq!(clock(0).day(LATE) + 1, clock(1).day(LATE));
        assert_eq!(clock(0).day(LATE), clock(-8).day(LATE));
        assert_eq!((clock(0).time(LATE), clock(1).time(LATE)), ("23:30".into(), "0:30".into()));
    }

    #[test]
    fn half_days_are_told_as_windows_does() {
        let time = |hours: i64| Clock { ahead: hours * 3600, halves: true }.time(LATE);
        assert_eq!([time(0), time(1), time(-11), time(2)], ["11:30 PM", "12:30 AM", "12:30 PM", "1:30 AM"]);
    }

    #[test]
    fn days_have_names() {
        let today = Clock::default().day(LATE);
        for (past, text) in [
            (-1, "Today"),
            (0, "Today"),
            (1, "Yesterday"),
            (2, "Mon, Dec 21"),
            (23, "Mon, Nov 30"),
            (357, "Wed, Dec 31"),
            (1028, "Thu, Feb 29"),
            (1027, "Fri, Mar 1"),
        ] {
            assert_eq!(name(today - past, today), text);
        }
    }
}
