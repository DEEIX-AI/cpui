//! Wall-clock times of day.

use std::fmt;

/// Seconds in a 24-hour day.
const SECONDS_PER_DAY: i64 = 86_400;

/// A 24-hour wall-clock time without a date or time zone.
///
/// Ordered from [`MIDNIGHT`](Time::MIDNIGHT) (`00:00:00`) to `23:59:59`; displays as ISO 8601
/// `09:30:00`.
///
/// # Examples
///
/// ```
/// use cpui::Time;
///
/// let time = Time::new(9, 30, 0).unwrap();
/// assert_eq!((time.hour(), time.minute(), time.second()), (9, 30, 0));
/// assert_eq!(time.to_string(), "09:30:00");
/// assert_eq!(time.add_minutes(45), Time::hm(10, 15).unwrap());
/// assert!(Time::new(24, 0, 0).is_none());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time {
    hour: u8,
    minute: u8,
    second: u8,
}

impl Time {
    /// Start of the day (`00:00:00`).
    pub const MIDNIGHT: Time = Time {
        hour: 0,
        minute: 0,
        second: 0,
    };

    /// Midday (`12:00:00`).
    pub const NOON: Time = Time {
        hour: 12,
        minute: 0,
        second: 0,
    };

    /// Returns the time `hour`:`minute`:`second`.
    ///
    /// Returns `None` when `hour` is outside 0–23 or `minute` or `second` is outside 0–59.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert!(Time::new(23, 59, 59).is_some());
    /// assert!(Time::new(24, 0, 0).is_none());
    /// assert!(Time::new(12, 60, 0).is_none());
    /// assert!(Time::new(12, 0, 60).is_none());
    /// ```
    pub const fn new(hour: u8, minute: u8, second: u8) -> Option<Time> {
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        Some(Time {
            hour,
            minute,
            second,
        })
    }

    /// Returns the time `hour`:`minute`:00.
    ///
    /// Returns `None` when `hour` is outside 0–23 or `minute` is outside 0–59.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert_eq!(Time::hm(14, 5), Time::new(14, 5, 0));
    /// assert!(Time::hm(24, 0).is_none());
    /// ```
    pub const fn hm(hour: u8, minute: u8) -> Option<Time> {
        Time::new(hour, minute, 0)
    }

    /// Returns the current local wall-clock time in the system's time zone.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// let now = Time::now();
    /// assert!(now.hour() < 24 && now.minute() < 60 && now.second() < 60);
    /// ```
    pub fn now() -> Time {
        let (hour, minute, second) = crate::platform::local_time();
        Time::new(hour, minute, second).unwrap_or(Time::MIDNIGHT)
    }

    /// Parses an ISO 8601 `HH:MM` or `HH:MM:SS` time string.
    ///
    /// Returns `None` for any other format or out-of-range component.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert_eq!(Time::parse("09:30"), Time::hm(9, 30));
    /// assert_eq!(Time::parse("23:59:59"), Time::new(23, 59, 59));
    /// assert!(Time::parse("9:30").is_none());
    /// assert!(Time::parse("24:00:00").is_none());
    /// ```
    pub const fn parse(s: &str) -> Option<Time> {
        const fn pair(hi: u8, lo: u8) -> Option<u8> {
            if !hi.is_ascii_digit() || !lo.is_ascii_digit() {
                return None;
            }
            Some((hi - b'0') * 10 + (lo - b'0'))
        }
        let (h, m, sec) = match *s.as_bytes() {
            [h1, h2, b':', m1, m2] => {
                let Some(h) = pair(h1, h2) else { return None };
                let Some(m) = pair(m1, m2) else { return None };
                (h, m, 0)
            }
            [h1, h2, b':', m1, m2, b':', s1, s2] => {
                let Some(h) = pair(h1, h2) else { return None };
                let Some(m) = pair(m1, m2) else { return None };
                let Some(sec) = pair(s1, s2) else { return None };
                (h, m, sec)
            }
            _ => return None,
        };
        Time::new(h, m, sec)
    }

    /// Returns the time `seconds` after midnight, or `None` if `seconds >= 86_400`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert_eq!(Time::from_seconds(0), Some(Time::MIDNIGHT));
    /// assert_eq!(Time::from_seconds(43_200), Some(Time::NOON));
    /// assert_eq!(Time::from_seconds(86_399), Time::new(23, 59, 59));
    /// assert!(Time::from_seconds(86_400).is_none());
    /// ```
    pub const fn from_seconds(seconds: u32) -> Option<Time> {
        if seconds >= SECONDS_PER_DAY as u32 {
            return None;
        }
        Some(Time {
            hour: (seconds / 3_600) as u8,
            minute: ((seconds % 3_600) / 60) as u8,
            second: (seconds % 60) as u8,
        })
    }

    /// Returns the hour, 0–23.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert_eq!(Time::new(14, 30, 5).unwrap().hour(), 14);
    /// ```
    pub const fn hour(self) -> u8 {
        self.hour
    }

    /// Returns the minute, 0–59.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert_eq!(Time::new(14, 30, 5).unwrap().minute(), 30);
    /// ```
    pub const fn minute(self) -> u8 {
        self.minute
    }

    /// Returns the second, 0–59.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert_eq!(Time::new(14, 30, 5).unwrap().second(), 5);
    /// ```
    pub const fn second(self) -> u8 {
        self.second
    }

    /// Returns the number of seconds since [`MIDNIGHT`](Time::MIDNIGHT), 0–86,399.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert_eq!(Time::MIDNIGHT.to_seconds(), 0);
    /// assert_eq!(Time::NOON.to_seconds(), 43_200);
    /// assert_eq!(Time::new(1, 2, 3).unwrap().to_seconds(), 3_723);
    /// ```
    pub const fn to_seconds(self) -> u32 {
        self.hour as u32 * 3_600 + self.minute as u32 * 60 + self.second as u32
    }

    /// Returns how many seconds later `other` is on the same day; negative if it is earlier.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// let start = Time::hm(9, 0).unwrap();
    /// let end = Time::hm(9, 30).unwrap();
    /// assert_eq!(start.seconds_until(end), 1_800);
    /// assert_eq!(end.seconds_until(start), -1_800);
    /// ```
    pub const fn seconds_until(self, other: Time) -> i32 {
        other.to_seconds() as i32 - self.to_seconds() as i32
    }

    /// Returns the time `seconds` later (earlier if negative), wrapping around midnight.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// let end = Time::new(23, 59, 59).unwrap();
    /// assert_eq!(end.add_seconds(1), Time::MIDNIGHT);
    /// assert_eq!(Time::MIDNIGHT.add_seconds(-1), end);
    /// ```
    pub const fn add_seconds(self, seconds: i64) -> Time {
        let total =
            (self.to_seconds() as i64 + seconds.rem_euclid(SECONDS_PER_DAY)) % SECONDS_PER_DAY;
        let s = total as u32;
        Time {
            hour: (s / 3_600) as u8,
            minute: ((s % 3_600) / 60) as u8,
            second: (s % 60) as u8,
        }
    }

    /// Returns the time `minutes` later (earlier if negative), wrapping around midnight.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// let late = Time::hm(23, 30).unwrap();
    /// assert_eq!(late.add_minutes(45), Time::hm(0, 15).unwrap());
    /// assert_eq!(Time::hm(0, 15).unwrap().add_minutes(-45), late);
    /// ```
    pub const fn add_minutes(self, minutes: i64) -> Time {
        self.add_seconds(minutes.rem_euclid(1_440) * 60)
    }

    /// Returns the time `hours` later (earlier if negative), wrapping around midnight.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Time;
    ///
    /// assert_eq!(Time::NOON.add_hours(14), Time::hm(2, 0).unwrap());
    /// assert_eq!(Time::hm(2, 0).unwrap().add_hours(-5), Time::hm(21, 0).unwrap());
    /// ```
    pub const fn add_hours(self, hours: i64) -> Time {
        self.add_seconds(hours.rem_euclid(24) * 3_600)
    }
}

/// Written as ISO 8601 `hour:minute:second`.
impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}

/// The UTC time of day at `seconds` seconds since the Unix epoch.
#[cfg_attr(any(windows, target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn utc_time(seconds: i64) -> (u8, u8, u8) {
    let s = seconds.rem_euclid(SECONDS_PER_DAY) as u32;
    ((s / 3_600) as u8, ((s % 3_600) / 60) as u8, (s % 60) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_second_of_the_day_round_trips_and_orders() {
        let mut prev: Option<Time> = None;
        for sec in 0..SECONDS_PER_DAY as u32 {
            let time = Time::from_seconds(sec).unwrap();
            assert_eq!(time.to_seconds(), sec);
            assert_eq!(
                Time::new(time.hour(), time.minute(), time.second()),
                Some(time)
            );
            if let Some(earlier) = prev {
                assert!(earlier < time);
                assert_eq!(earlier.seconds_until(time), 1);
            }
            prev = Some(time);
        }
        assert!(Time::from_seconds(SECONDS_PER_DAY as u32).is_none());
    }

    #[test]
    fn wrapping_arithmetic_handles_extremes_without_overflow() {
        let t = Time::new(10, 20, 30).unwrap();
        assert_eq!(t.add_seconds(SECONDS_PER_DAY), t);
        assert_eq!(t.add_seconds(-SECONDS_PER_DAY), t);
        assert_eq!(t.add_minutes(1_440), t);
        assert_eq!(t.add_hours(24), t);
        // Extreme i64 values must not panic or overflow.
        let _ = t.add_seconds(i64::MAX);
        let _ = t.add_seconds(i64::MIN);
        let _ = t.add_minutes(i64::MAX);
        let _ = t.add_minutes(i64::MIN);
        let _ = t.add_hours(i64::MAX);
        let _ = t.add_hours(i64::MIN);
    }

    #[test]
    fn parse_and_display_round_trip() {
        for sample in ["00:00:00", "09:05:07", "12:00:00", "23:59:59"] {
            let t = Time::parse(sample).unwrap();
            assert_eq!(t.to_string(), sample);
        }
        assert_eq!(Time::parse("08:15"), Time::new(8, 15, 0));
        for bad in [
            "",
            "8:15",
            "08:5",
            "08:15:5",
            "24:00",
            "23:60",
            "23:59:60",
            "08-15",
            "08:15:00 ",
            "ab:cd",
        ] {
            assert!(Time::parse(bad).is_none(), "expected None for {bad:?}");
        }
    }

    #[test]
    fn utc_times_follow_the_epoch() {
        assert_eq!(utc_time(0), (0, 0, 0));
        assert_eq!(utc_time(-1), (23, 59, 59));
        assert_eq!(utc_time(43_200), (12, 0, 0));
        assert_eq!(utc_time(1_700_000_000), (22, 13, 20));
    }

    #[test]
    fn now_is_a_valid_wall_clock_time() {
        let now = Time::now();
        assert!(now.hour() < 24);
        assert!(now.minute() < 60);
        assert!(now.second() < 60);
    }
}
