// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use time::{Date, Month, OffsetDateTime};

/// One global event-time retention horizon. Calendar arithmetic is always UTC.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Period {
    Seconds(i64),
    Months(u16),
    Years(u16),
}

impl Period {
    pub(super) fn parse(
        seconds: Option<i64>,
        months: Option<u16>,
        years: Option<u16>,
    ) -> Result<Option<Self>, std::io::Error> {
        let period = match (seconds, months, years) {
            (None, None, None) => None,
            (Some(s @ 1..=9_223_372_036), None, None) => Some(Self::Seconds(s)),
            (None, Some(m @ 1..=3600), None) => Some(Self::Months(m)),
            (None, None, Some(y @ 1..=300)) => Some(Self::Years(y)),
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "select at most one positive retention_seconds (up to 9223372036), retention_months (3600) or retention_years (300)",
                ));
            }
        };
        Ok(period)
    }

    pub(super) fn cutoff(self, now_ns: i64) -> Result<i64, rustyhistorian::Error> {
        let months = match self {
            Self::Seconds(n) => return Ok(now_ns.saturating_sub(n * 1_000_000_000)),
            Self::Months(n) => i32::from(n),
            Self::Years(n) => i32::from(n) * 12,
        };
        let invalid = |_| rustyhistorian::Error::Invalid("retention date outside calendar");
        let now = OffsetDateTime::from_unix_timestamp_nanos(i128::from(now_ns)).map_err(invalid)?;
        let ordinal = now.year() * 12 + i32::from(now.month() as u8) - 1 - months;
        let year = ordinal.div_euclid(12);
        let month = Month::try_from((ordinal.rem_euclid(12) + 1) as u8).map_err(invalid)?;
        let day = now.day().min(month.length(year));
        let date = Date::from_calendar_date(year, month, day).map_err(invalid)?;
        let cutoff = now.replace_date(date).unix_timestamp_nanos();
        Ok(i64::try_from(cutoff).unwrap_or(i64::MIN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(y: i32, m: u8, d: u8) -> i64 {
        Date::from_calendar_date(y, Month::try_from(m).unwrap(), d)
            .unwrap()
            .with_hms_nano(12, 34, 56, 123456789)
            .unwrap()
            .assume_utc()
            .unix_timestamp_nanos() as i64
    }

    #[test]
    fn utc_calendar_retention_preserves_time_and_clamps_the_day() {
        for (now, period, expected) in [
            (stamp(2024, 3, 31), Period::Months(1), stamp(2024, 2, 29)),
            (stamp(2025, 3, 31), Period::Months(1), stamp(2025, 2, 28)),
            (stamp(2024, 2, 29), Period::Years(10), stamp(2014, 2, 28)),
            (stamp(2026, 1, 1), Period::Months(1), stamp(2025, 12, 1)),
            (stamp(1970, 1, 1), Period::Months(1), stamp(1969, 12, 1)),
            (i64::MIN, Period::Years(300), i64::MIN),
        ] {
            assert_eq!(period.cutoff(now).unwrap(), expected);
        }
    }

    #[test]
    fn no_expiry_by_default_and_no_ambiguous_units() {
        assert_eq!(Period::parse(None, None, None).unwrap(), None);
        assert!(Period::parse(Some(1), None, Some(10)).is_err());
        assert!(Period::parse(None, Some(1), Some(10)).is_err());
        assert!(Period::parse(None, Some(0), None).is_err());
        assert!(Period::parse(Some(i64::MAX), None, None).is_err());
        assert_eq!(
            Period::parse(Some(15), None, None)
                .unwrap()
                .unwrap()
                .cutoff(7)
                .unwrap(),
            -14_999_999_993
        );
    }
}
