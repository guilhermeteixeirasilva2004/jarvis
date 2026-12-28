use std::fmt;

const MILLIS_PER_DAY: u64 = 86_400_000;

/// Instante em UTC, com precisão de milissegundo. O texto segue a RFC 3339.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(u64);

/// Dia do calendário em UTC, no formato `AAAA-MM-DD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: u64,
    month: u64,
    day: u64,
}

impl Timestamp {
    /// Milissegundos desde 1970-01-01T00:00:00Z.
    #[must_use]
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    #[must_use]
    pub const fn as_millis(self) -> u64 {
        self.0
    }

    /// Para em 1970 em vez de estourar.
    #[must_use]
    pub const fn minus_days(self, days: u64) -> Self {
        Self(self.0.saturating_sub(days.saturating_mul(MILLIS_PER_DAY)))
    }

    #[must_use]
    pub const fn date(self) -> Date {
        Date::from_days(self.0 / MILLIS_PER_DAY)
    }
}

impl Date {
    /// Algoritmo `civil_from_days`, de Howard Hinnant. O ano começa em março
    /// para que o dia bissexto seja sempre o último.
    const fn from_days(days_since_epoch: u64) -> Self {
        let days = days_since_epoch + 719_468;
        let era = days / 146_097;
        let day_of_era = days % 146_097;
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        let next_year = if month <= 2 { 1 } else { 0 };
        Self {
            year: year_of_era + era * 400 + next_year,
            month,
            day: day_of_year - (153 * shifted_month + 2) / 5 + 1,
        }
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let millis = self.0 % MILLIS_PER_DAY;
        let seconds = millis / 1_000;
        write!(
            f,
            "{}T{:02}:{:02}:{:02}.{:03}Z",
            self.date(),
            seconds / 3_600,
            seconds / 60 % 60,
            seconds % 60,
            millis % 1_000
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_instants() {
        // Conferidos com `date -u -d @N`.
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00.007Z"),
            (951_782_399, "2000-02-28T23:59:59.007Z"),
            (951_782_400, "2000-02-29T00:00:00.007Z"),
            (1_798_416_000, "2026-12-28T00:00:00.007Z"),
            (4_107_542_400, "2100-03-01T00:00:00.007Z"),
        ] {
            assert_eq!(
                Timestamp::from_millis(seconds * 1_000 + 7).to_string(),
                text
            );
        }
    }

    #[test]
    fn every_day_follows_the_calendar_for_400_years() {
        let mut previous = Timestamp::from_millis(0).date();
        for day in 1..=146_097 {
            let date = Timestamp::from_millis(day * MILLIS_PER_DAY).date();
            let leap = previous.year.is_multiple_of(4)
                && (!previous.year.is_multiple_of(100) || previous.year.is_multiple_of(400));
            let last_day = match previous.month {
                2 if leap => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            let expected = match (previous.month, previous.day) {
                (12, 31) => (previous.year + 1, 1, 1),
                (month, day) if day == last_day => (previous.year, month + 1, 1),
                (month, day) => (previous.year, month, day + 1),
            };
            assert_eq!((date.year, date.month, date.day), expected);
            previous = date;
        }
    }

    #[test]
    fn minus_days_stops_at_the_epoch() {
        let at = Timestamp::from_millis(3 * MILLIS_PER_DAY);
        assert_eq!(at.minus_days(2).date().to_string(), "1970-01-02");
        assert_eq!(at.minus_days(u64::MAX), Timestamp::from_millis(0));
    }
}
