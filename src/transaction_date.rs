use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Datelike, FixedOffset};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const FORMAT: &str = "%Y-%m-%d %H:%M:%S%z";

/// A transaction timestamp with a UTC offset and whole-second precision.
///
/// The Sumsub wire format is `YYYY-MM-DD HH:MM:SS±HHMM`, for example
/// `2025-04-04 13:50:00+0100`. Supported local dates are 1900-01-01 through
/// 2299-12-31, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransactionDate(DateTime<FixedOffset>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("expected a transaction date in YYYY-MM-DD HH:MM:SS±HHMM format, from 1900 through 2299")]
pub struct InvalidTransactionDate;

impl TransactionDate {
    pub fn as_datetime(&self) -> &DateTime<FixedOffset> {
        &self.0
    }
}

impl TryFrom<DateTime<FixedOffset>> for TransactionDate {
    type Error = InvalidTransactionDate;

    fn try_from(date: DateTime<FixedOffset>) -> Result<Self, Self::Error> {
        let local = date.naive_utc().checked_add_offset(*date.offset());
        if !local.is_some_and(|local| (1900..=2299).contains(&local.year()))
            || date.timestamp_subsec_nanos() != 0
            || date.offset().local_minus_utc() % 60 != 0
        {
            return Err(InvalidTransactionDate);
        }
        Ok(Self(date))
    }
}

impl FromStr for TransactionDate {
    type Err = InvalidTransactionDate;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let date =
            DateTime::parse_from_str(raw, FORMAT).map_err(|_invalid| InvalidTransactionDate)?;
        let date = Self::try_from(date)?;
        if date.to_string() != raw {
            return Err(InvalidTransactionDate);
        }
        Ok(date)
    }
}

impl fmt::Display for TransactionDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.format(FORMAT).fmt(f)
    }
}

impl Serialize for TransactionDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for TransactionDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn round_trips_sumsub_dates_with_an_offset() {
        let date: TransactionDate = "2025-04-04 13:50:00-0330".parse().unwrap();
        assert_eq!(date.as_datetime().offset().local_minus_utc(), -12_600);
        assert_eq!(date.to_string(), "2025-04-04 13:50:00-0330");
        let json = serde_json::to_string(&date).unwrap();
        assert_eq!(json, r#""2025-04-04 13:50:00-0330""#);
        assert_eq!(
            serde_json::from_str::<TransactionDate>(&json).unwrap(),
            date
        );
    }

    #[test]
    fn rejects_invalid_and_non_wire_dates() {
        for input in [
            "any string",
            "2025-02-29 13:50:00+0100",
            "2025-04-04 13:50:00",
            "2025-4-4 13:50:00+0100",
            "2025-04-04 13:50:00+01:00",
        ] {
            assert_eq!(
                input.parse::<TransactionDate>(),
                Err(InvalidTransactionDate)
            );
        }
    }

    #[test]
    fn accepts_the_supported_date_boundaries_only() {
        for input in ["1900-01-01 00:00:00+0100", "2299-12-31 23:59:59-0100"] {
            assert_eq!(input.parse::<TransactionDate>().unwrap().to_string(), input);
        }
        for input in ["1899-12-31 23:59:59-0100", "2300-01-01 00:00:00+0100"] {
            assert_eq!(
                input.parse::<TransactionDate>(),
                Err(InvalidTransactionDate)
            );
        }
    }

    #[test]
    fn does_not_silently_truncate_typed_timestamps() {
        let date = DateTime::parse_from_rfc3339("2025-04-04T13:50:00.001+01:00").unwrap();
        assert_eq!(TransactionDate::try_from(date), Err(InvalidTransactionDate));
        let date = FixedOffset::east_opt(1)
            .unwrap()
            .with_ymd_and_hms(2025, 4, 4, 13, 50, 0)
            .unwrap();
        assert_eq!(TransactionDate::try_from(date), Err(InvalidTransactionDate));
        let date = DateTime::parse_from_rfc3339("2025-04-04T13:50:00+01:00").unwrap();
        assert_eq!(
            TransactionDate::try_from(date).unwrap().to_string(),
            "2025-04-04 13:50:00+0100"
        );
    }
}
