//! Exact RFC3339 comparison without rewriting retained timestamp text.
use chrono::{DateTime, Duration, FixedOffset};
use rusqlite::{functions::FunctionFlags, types::ValueRef, Connection};
use std::cmp::Ordering;

/// A validated instant with every accepted fractional digit retained. Chrono
/// validates the calendar/offset and supplies whole UTC seconds; its nanosecond
/// truncation is never used for fractional comparison or window boundaries.
#[derive(Debug, Clone)]
pub struct Timestamp {
    key: Vec<u8>,
    calendar: DateTime<FixedOffset>,
    fraction: String,
    original: String,
}

impl PartialEq for Timestamp {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl Eq for Timestamp {}
impl PartialOrd for Timestamp {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Timestamp {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key.cmp(&other.key)
    }
}
impl Timestamp {
    pub fn to_rfc3339(&self) -> String {
        self.original.clone()
    }

    /// Subtract integral minutes while preserving the complete fraction.
    pub fn minutes_before(&self, minutes: i64) -> Option<Self> {
        let shifted = self
            .calendar
            .checked_sub_signed(Duration::try_minutes(minutes)?)?;
        let fraction = if self.fraction.is_empty() {
            String::new()
        } else {
            format!(".{}", self.fraction)
        };
        parse(&format!(
            "{}{fraction}{}",
            shifted.format("%Y-%m-%dT%H:%M:%S"),
            shifted.format("%:z")
        ))
    }
}

pub fn parse(value: &str) -> Option<Timestamp> {
    let calendar = DateTime::parse_from_rfc3339(value).ok()?;
    let fraction = value
        .split_once('.')
        .map(|(_, tail)| {
            let count = tail.bytes().take_while(u8::is_ascii_digit).count();
            tail[..count].trim_end_matches('0').to_owned()
        })
        .unwrap_or_default();
    // Sign-adjusted big-endian whole seconds; leap-second flag; decimal digits
    // encoded as 1..10 with a zero terminator. Comparing these canonical numeric
    // keys preserves fractional order at arbitrary accepted precision. A shorter
    // equal prefix denotes a smaller fraction; trailing zeros compare equal.
    let mut key = Vec::with_capacity(10 + fraction.len());
    key.extend_from_slice(&((calendar.timestamp() as u64) ^ (1_u64 << 63)).to_be_bytes());
    key.push((calendar.timestamp_subsec_nanos() / 1_000_000_000) as u8);
    key.extend(fraction.bytes().map(|digit| digit - b'0' + 1));
    key.push(0);
    Some(Timestamp {
        key,
        calendar,
        fraction,
        original: value.to_owned(),
    })
}

fn key(value: &str) -> Option<Vec<u8>> {
    parse(value).map(|instant| instant.key)
}

pub(crate) fn register(connection: &Connection) -> rusqlite::Result<()> {
    connection.create_scalar_function(
        "sm_time",
        1,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_INNOCUOUS,
        |context| {
            // Hidden malformed values must not fail even if evaluated before
            // visibility predicates. They have no chronological comparison key.
            Ok(match context.get_raw(0) {
                ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok().and_then(key),
                _ => None,
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c1_keys_preserve_nanoseconds_offsets_and_pre_epoch_order() {
        assert!(key("1969-12-31T23:59:59.999999999Z") < key("1970-01-01T00:00:00Z"));
        assert!(key("2026-09-20T20:00:00.000000001Z") < key("2026-09-20T20:00:00.000000002Z"));
        assert_eq!(
            key("2026-09-20T20:00:00.1Z"),
            key("2026-09-21T19:00:00.100000000+23:00")
        );
        assert!(key("2026-09-20T20:00:00.1234567891Z") < key("2026-09-20T20:00:00.1234567892Z"));
        assert_eq!(
            key("2026-09-20T20:00:00.1Z"),
            key("2026-09-20T20:00:00.10000000000Z")
        );
        assert!(key("malformed").is_none());
    }
    #[test]
    fn c1_key_agrees_with_chrono_for_supported_leap_second_and_offset_cases() {
        let values = [
            "2016-12-31T23:59:59.999Z",
            "2016-12-31T23:59:60Z",
            "2016-12-31T23:59:60.999999999Z",
            "2017-01-01T00:00:00Z",
            "2017-01-01T01:00:00+01:00",
        ];
        for left in values {
            for right in values {
                assert_eq!(
                    key(left).cmp(&key(right)),
                    DateTime::parse_from_rfc3339(left)
                        .unwrap()
                        .cmp(&DateTime::parse_from_rfc3339(right).unwrap())
                );
            }
        }
    }
}
