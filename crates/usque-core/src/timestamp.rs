//! UTC instants and the existing RFC 3339 wire representations.

use std::{fmt, time::SystemTime};

use jiff::{Timestamp, civil::DateTime, tz::Offset};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcTimestamp(Timestamp);

impl UtcTimestamp {
    pub fn now() -> Self {
        Self(Timestamp::now())
    }

    pub fn parse_rfc3339(value: &str) -> Option<Self> {
        parse_with_offset(value).map(|(timestamp, _)| timestamp)
    }

    pub fn timestamp_millis(self) -> i64 {
        // Unix milliseconds floor instants before the epoch, including those
        // that are less than a whole millisecond away.
        self.0.as_nanosecond().div_euclid(1_000_000) as i64
    }

    pub fn milliseconds_since(self, earlier: Self) -> i64 {
        self.0.duration_since(earlier.0).as_millis() as i64
    }

    pub fn to_rfc3339_millis(self) -> String {
        format!("{:.3}", self.0)
    }

    pub fn to_rfc3339_with_utc_offset(self) -> String {
        self.format_with_offset(Offset::UTC)
    }

    fn format_with_offset(self, offset: Offset) -> String {
        let precision = self.fractional_precision();
        let timestamp = self.0.display_with_offset(offset);
        format!("{timestamp:.precision$}")
    }

    fn fractional_precision(self) -> usize {
        let nanos = self.0.subsec_nanosecond();
        if nanos == 0 {
            0
        } else if nanos % 1_000_000 == 0 {
            3
        } else if nanos % 1_000 == 0 {
            6
        } else {
            9
        }
    }
}

impl From<SystemTime> for UtcTimestamp {
    fn from(value: SystemTime) -> Self {
        Self(Timestamp::try_from(value).expect("system time is within the timestamp range"))
    }
}

impl fmt::Display for UtcTimestamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let precision = self.fractional_precision();
        write!(formatter, "{:.precision$}", self.0)
    }
}

impl Serialize for UtcTimestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for UtcTimestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse_rfc3339(&value).ok_or_else(|| de::Error::custom("invalid RFC 3339 timestamp"))
    }
}

/// Normalize a parsed log timestamp while preserving its numeric UTC offset.
pub fn normalize_rfc3339_with_offset(value: &str) -> Option<String> {
    let (timestamp, offset) = parse_with_offset(value)?;
    Some(timestamp.format_with_offset(offset))
}

fn parse_with_offset(value: &str) -> Option<(UtcTimestamp, Offset)> {
    // Jiff's parser also accepts Temporal and ISO 8601 extensions. Keep the
    // RFC 3339 shape required by the indexed timestamps and exported logs.
    let (date_time, suffix) = value.split_at_checked(19)?;
    if !matches!(
        date_time.as_bytes(),
        [
            _,
            _,
            _,
            _,
            b'-',
            _,
            _,
            b'-',
            _,
            _,
            b'T' | b't' | b' ',
            _,
            _,
            b':',
            _,
            _,
            b':',
            _,
            _
        ]
    ) {
        return None;
    }
    let (date_time, offset_text) = if let Some(fraction) = suffix.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        // Accept the full RFC 3339 fraction syntax and retain nanoseconds,
        // matching the previous parser's handling of excess digits.
        (&value[..20 + digits.min(9)], &fraction[digits..])
    } else {
        (date_time, suffix)
    };
    let offset = match offset_text.as_bytes() {
        [b'Z' | b'z'] => Offset::UTC,
        [
            sign @ (b'+' | b'-'),
            b'0'..=b'2',
            b'0'..=b'9',
            b':',
            b'0'..=b'5',
            b'0'..=b'9',
        ] => {
            let hours: i32 = offset_text[1..3].parse().ok()?;
            if hours >= 24 {
                return None;
            }
            let minutes: i32 = offset_text[4..6].parse().ok()?;
            let seconds = hours * 3600 + minutes * 60;
            Offset::from_seconds(if *sign == b'-' { -seconds } else { seconds }).ok()?
        }
        _ => return None,
    };
    let local: DateTime = date_time.parse().ok()?;
    Some((UtcTimestamp(offset.to_timestamp(local).ok()?), offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_json_timestamps_keep_the_wire_precision_and_utc_suffix() {
        for old in [
            "2026-11-30T12:34:56Z",
            "2026-11-30T12:34:56.120Z",
            "2026-11-30T12:34:56.123450Z",
            "2026-11-30T12:34:56.123456780Z",
        ] {
            let json = format!("\"{old}\"");
            let timestamp: UtcTimestamp = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&timestamp).unwrap(), json);
        }

        let old = "\"2026-11-30T20:34:56.120+08:00\"";
        let timestamp: UtcTimestamp = serde_json::from_str(old).unwrap();
        assert_eq!(
            serde_json::to_string(&timestamp).unwrap(),
            "\"2026-11-30T12:34:56.120Z\""
        );
        assert_eq!(
            timestamp.to_rfc3339_with_utc_offset(),
            "2026-11-30T12:34:56.120+00:00"
        );
        assert_eq!(
            normalize_rfc3339_with_offset("2026-11-30T20:34:56.12+08:00").as_deref(),
            Some("2026-11-30T20:34:56.120+08:00")
        );
        assert_eq!(
            normalize_rfc3339_with_offset("2026-11-30t12:34:56.1234567891z").as_deref(),
            Some("2026-11-30T12:34:56.123456789+00:00")
        );
    }

    #[test]
    fn unix_milliseconds_and_duration_truncation_match_existing_values() {
        let early = UtcTimestamp::parse_rfc3339("1969-12-31T23:59:59.999999999Z").unwrap();
        let epoch = UtcTimestamp::from(SystemTime::UNIX_EPOCH);
        let later = UtcTimestamp::parse_rfc3339("1970-01-01T00:00:00.025999999Z").unwrap();
        assert_eq!(early.timestamp_millis(), -1);
        assert_eq!(early.milliseconds_since(epoch), 0);
        assert_eq!(later.milliseconds_since(epoch), 25);
        assert_eq!(epoch.to_rfc3339_millis(), "1970-01-01T00:00:00.000Z");
        assert_eq!(later.to_rfc3339_millis(), "1970-01-01T00:00:00.025Z");
    }

    #[test]
    fn rfc3339_projection_rejects_invalid_dates_and_extended_timezone_syntax() {
        for invalid in [
            "2026-02-29T12:34:56Z",
            "2026-11-30T12:34:56",
            "2026-11-30T12:34:56.Z",
            "2026-11-30T12:34:56Z[UTC]",
            "2026-11-30T12:34:56+24:00",
        ] {
            assert_eq!(normalize_rfc3339_with_offset(invalid), None);
        }
    }
}
