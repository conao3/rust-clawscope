use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use chrono::{DateTime, Utc};
use clap::ValueEnum;
use serde::Serialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use unicode_width::UnicodeWidthStr;

use crate::error::{Error, Result, other, target};
use crate::generated::clawscope as rules;
use crate::grammar::pascal_case;
use crate::output::{OutputFormat, render_json, render_table, sanitize_terminal_text};
use crate::stream::{StreamError, WINDOW_BYTES, read_object};

/// What a valid session entry holds, for warnings and errors about invalid ones.
pub const EXPECTED_UPDATED_AT: &str =
    "an updatedAt timestamp in milliseconds, at most 5 minutes in the future";
const MAX_SESSIONS_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Stopped,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Stopped => "stopped",
        }
    }
}

impl From<rules::Status> for Status {
    fn from(status: rules::Status) -> Self {
        match status {
            rules::Status::Active => Self::Active,
            rules::Status::Stopped => Self::Stopped,
        }
    }
}

impl From<Status> for rules::Status {
    fn from(status: Status) -> Self {
        match status {
            Status::Active => Self::Active,
            Status::Stopped => Self::Stopped,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Report {
    sessions: Vec<Summary>,
    #[serde(skip)]
    pub skipped: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Summary {
    session_key: String,
    status: Status,
    updated_at: String,
    last_active: String,
}

struct OptionalUpdatedAt(Option<i64>);

impl<'de> de::Deserialize<'de> for OptionalUpdatedAt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct OptionalI64Visitor;

        impl<'de> Visitor<'de> for OptionalI64Visitor {
            type Value = OptionalUpdatedAt;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON value")
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> std::result::Result<Self::Value, E> {
                Ok(OptionalUpdatedAt(Some(value)))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> std::result::Result<Self::Value, E> {
                Ok(OptionalUpdatedAt(i64::try_from(value).ok()))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> std::result::Result<Self::Value, E> {
                Ok(OptionalUpdatedAt(truncate_to_i64(value)))
            }

            fn visit_bool<E: de::Error>(self, _value: bool) -> std::result::Result<Self::Value, E> {
                Ok(OptionalUpdatedAt(None))
            }

            fn visit_str<E: de::Error>(self, _value: &str) -> std::result::Result<Self::Value, E> {
                Ok(OptionalUpdatedAt(None))
            }

            fn visit_none<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(OptionalUpdatedAt(None))
            }

            fn visit_unit<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(OptionalUpdatedAt(None))
            }

            fn visit_some<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> std::result::Result<Self::Value, D::Error> {
                deserializer.deserialize_any(self)
            }

            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(OptionalUpdatedAt(None))
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(OptionalUpdatedAt(None))
            }
        }

        deserializer.deserialize_any(OptionalI64Visitor)
    }
}

/// Drops the fraction of a finite number, or returns `None` when the rest does not fit `i64`.
fn truncate_to_i64(value: f64) -> Option<i64> {
    // -2^63 is an f64 but i64::MAX is not, so the upper bound is the exclusive 2^63.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    (-LIMIT..LIMIT).contains(&value).then_some(value as i64)
}

/// Whether a field name is `updatedAt`, without a copy of the name.
struct IsUpdatedAt(bool);

impl<'de> de::Deserialize<'de> for IsUpdatedAt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct NameVisitor;

        impl Visitor<'_> for NameVisitor {
            type Value = IsUpdatedAt;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a field name")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<Self::Value, E> {
                Ok(IsUpdatedAt(value == "updatedAt"))
            }
        }

        deserializer.deserialize_str(NameVisitor)
    }
}

struct SessionEntry(Option<DateTime<Utc>>);

impl<'de> de::Deserialize<'de> for SessionEntry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct EntryVisitor;

        impl<'de> Visitor<'de> for EntryVisitor {
            type Value = SessionEntry;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a session entry")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut updated_at = None;
                while let Some(IsUpdatedAt(is_updated_at)) = map.next_key()? {
                    if is_updated_at {
                        let raw: OptionalUpdatedAt = map.next_value()?;
                        updated_at = raw.0.and_then(DateTime::<Utc>::from_timestamp_millis);
                    } else {
                        let _: IgnoredAny = map.next_value()?;
                    }
                }
                Ok(SessionEntry(updated_at))
            }

            fn visit_i64<E: de::Error>(self, _value: i64) -> std::result::Result<Self::Value, E> {
                Ok(SessionEntry(None))
            }

            fn visit_u64<E: de::Error>(self, _value: u64) -> std::result::Result<Self::Value, E> {
                Ok(SessionEntry(None))
            }

            fn visit_f64<E: de::Error>(self, _value: f64) -> std::result::Result<Self::Value, E> {
                Ok(SessionEntry(None))
            }

            fn visit_bool<E: de::Error>(self, _value: bool) -> std::result::Result<Self::Value, E> {
                Ok(SessionEntry(None))
            }

            fn visit_str<E: de::Error>(self, _value: &str) -> std::result::Result<Self::Value, E> {
                Ok(SessionEntry(None))
            }

            fn visit_none<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(SessionEntry(None))
            }

            fn visit_unit<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(SessionEntry(None))
            }

            fn visit_some<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> std::result::Result<Self::Value, D::Error> {
                deserializer.deserialize_any(self)
            }

            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(SessionEntry(None))
            }
        }

        deserializer.deserialize_any(EntryVisitor)
    }
}

type SessionIndex = HashMap<String, Option<DateTime<Utc>>>;

fn read_index(
    input: impl Read,
    max_bytes: u64,
    window_bytes: usize,
) -> std::result::Result<SessionIndex, StreamError> {
    let mut entries = HashMap::new();
    read_object(
        input,
        max_bytes,
        window_bytes,
        "a JSON object mapping session keys to session entries",
        |key, SessionEntry(updated_at)| {
            // Duplicate keys follow last-write-wins semantics before counting skipped entries.
            entries.insert(key, updated_at);
        },
    )?;
    Ok(entries)
}

fn read_error(path: &Path, error: impl fmt::Display) -> Error {
    target(format!(
        "Failed to read sessions file: {}: {error}",
        path.display()
    ))
}

/// Lists the sessions of the file, newest first. `on_skip` receives the raw key of every invalid
/// entry in key order, also when there is no valid one and the call fails.
pub fn list(
    path: &Path,
    status: Option<Status>,
    limit: Option<usize>,
    on_skip: impl FnMut(&str),
) -> Result<Report> {
    let file = File::open(path).map_err(|error| read_error(path, error))?;
    parse(
        file,
        path,
        Utc::now().timestamp_millis(),
        status,
        limit,
        on_skip,
    )
}

fn parse(
    input: impl Read,
    path: &Path,
    now_ms: i64,
    status_filter: Option<Status>,
    limit: Option<usize>,
    mut on_skip: impl FnMut(&str),
) -> Result<Report> {
    // The whole index must be a JSON object, but a bad entry should not hide valid ones.
    let entries =
        read_index(input, MAX_SESSIONS_FILE_BYTES, WINDOW_BYTES).map_err(|error| match error {
            StreamError::Read(message) => read_error(path, message),
            StreamError::Parse(message) => {
                target(format!("Failed to parse {}: {message}", path.display()))
            }
        })?;
    let total = entries.len();
    let mut skipped_keys = Vec::new();
    let mut sessions = Vec::new();
    for (key, updated_at) in entries {
        match updated_at.map(|time| time.timestamp_millis()) {
            Some(updated_at) if rules::is_plausible(now_ms.into(), updated_at.into()) => {
                sessions.push(rules::Entry {
                    key,
                    updated_at: updated_at.into(),
                });
            }
            _ => skipped_keys.push(key),
        }
    }

    skipped_keys.sort_unstable();
    for key in &skipped_keys {
        on_skip(key);
    }
    let skipped = skipped_keys.len();
    if total != 0 && skipped == total {
        let noun = if skipped == 1 { "entry" } else { "entries" };
        return Err(target(format!(
            "Failed to parse {}: no valid sessions ({skipped} invalid {noun}); expected {EXPECTED_UPDATED_AT}",
            path.display()
        )));
    }

    let rows = rules::list_rows(
        now_ms.into(),
        status_filter.map(Into::into),
        limit.map(|limit| (limit as u64).into()),
        sessions,
    );
    let sessions = rows
        .into_iter()
        .map(|row| {
            let updated_at = i64::try_from(row.updated_at)
                .ok()
                .and_then(DateTime::<Utc>::from_timestamp_millis)
                .ok_or_else(|| other("a listed session has an invalid timestamp"))?;
            Ok(Summary {
                session_key: row.key,
                status: row.status.into(),
                updated_at: updated_at.to_rfc3339(),
                last_active: row.last_active,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Report { sessions, skipped })
}

pub fn render(mut report: Report, format: OutputFormat) -> Result<String> {
    if format != OutputFormat::Json {
        for session in &mut report.sessions {
            session.session_key = sanitize_terminal_text(&session.session_key).into_owned();
        }
    }

    if format == OutputFormat::Text {
        return Ok(render_text(&report));
    }
    let value = serde_json::to_value(report).map_err(|error| other(error.to_string()))?;
    if format == OutputFormat::Table {
        return Ok(render_table(&pascal_case("list-sessions"), &value));
    }
    render_json(&value)
}

fn render_text(report: &Report) -> String {
    let mut out = String::new();
    let width = report
        .sessions
        .iter()
        .map(|session| session.session_key.width())
        .max()
        .unwrap_or(0)
        .max("SESSION".len());
    let last_active_width = report
        .sessions
        .iter()
        .map(|session| session.last_active.width())
        .max()
        .unwrap_or(0)
        .max("LAST ACTIVE".len());

    let _ = writeln!(out, "{:<width$}  {:<8}  LAST ACTIVE", "SESSION", "STATUS");
    let _ = writeln!(out, "{}", "-".repeat(width + 2 + 8 + 2 + last_active_width));

    for session in &report.sessions {
        let key = &session.session_key;
        let padding = width - key.width();
        let _ = writeln!(
            out,
            "{key}{:padding$}  {:<8}  {}",
            "",
            session.status.as_str(),
            session.last_active
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIVE_WINDOW_MS: i64 = 5 * 60 * 1000;

    fn parse(
        content: &str,
        path: &Path,
        now_ms: i64,
        status: Option<Status>,
        limit: Option<usize>,
    ) -> Result<Report> {
        super::parse(content.as_bytes(), path, now_ms, status, limit, |_| ())
    }

    #[test]
    fn classifies_sessions_using_one_clock_and_orders_equal_times_by_key() {
        let report = parse(
            r#"{
                "b": {"updatedAt": 1000001},
                "a": {"updatedAt": 1000001},
                "recent": {"updatedAt": 700001},
                "boundary": {"updatedAt": 700000}
            }"#,
            Path::new("sessions.json"),
            1_000_000,
            None,
            None,
        )
        .unwrap();

        let rows: Vec<_> = report
            .sessions
            .iter()
            .map(|row| {
                (
                    row.session_key.as_str(),
                    row.status,
                    row.last_active.as_str(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("a", Status::Active, "just now"),
                ("b", Status::Active, "just now"),
                ("recent", Status::Active, "4 minutes ago"),
                ("boundary", Status::Stopped, "5 minutes ago"),
            ]
        );
    }

    #[test]
    fn formats_relative_time_boundaries() {
        for (age_ms, expected) in [
            (i64::MIN, "just now"),
            (5_999, "just now"),
            (6_000, "6 seconds ago"),
            (59_999, "59 seconds ago"),
            (60_000, "1 minute ago"),
            (120_000, "2 minutes ago"),
            (3_600_000, "1 hour ago"),
            (7_200_000, "2 hours ago"),
            (86_400_000, "1 day ago"),
            (172_800_000, "2 days ago"),
        ] {
            assert_eq!(rules::relative_time(age_ms.into()), expected);
        }
    }

    #[test]
    fn handles_duplicate_keys_last_write_wins() {
        let valid_valid = parse(
            r#"{"k": {"updatedAt": 1000}, "k": {"updatedAt": 2000}}"#,
            Path::new("sessions.json"),
            10_000,
            None,
            None,
        )
        .unwrap();
        assert_eq!(valid_valid.skipped, 0);
        assert_eq!(valid_valid.sessions.len(), 1);
        assert_eq!(
            valid_valid.sessions[0].updated_at,
            "1970-01-01T00:00:02+00:00"
        );

        let valid_invalid = parse(
            r#"{"k": {"updatedAt": 1000}, "k": {}}"#,
            Path::new("sessions.json"),
            10_000,
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(valid_invalid.exit_code(), 254);
        assert!(
            valid_invalid.message().contains("(1 invalid entry)"),
            "{}",
            valid_invalid.message()
        );

        let invalid_valid = parse(
            r#"{"k": {}, "k": {"updatedAt": 3000}}"#,
            Path::new("sessions.json"),
            10_000,
            None,
            None,
        )
        .unwrap();
        assert_eq!(invalid_valid.skipped, 0);
        assert_eq!(invalid_valid.sessions.len(), 1);
        assert_eq!(
            invalid_valid.sessions[0].updated_at,
            "1970-01-01T00:00:03+00:00"
        );
    }

    #[test]
    fn handles_timestamp_boundaries() {
        let min_valid = DateTime::<Utc>::MIN_UTC.timestamp_millis();
        let max_valid = DateTime::<Utc>::MAX_UTC.timestamp_millis();
        assert!(DateTime::<Utc>::from_timestamp_millis(min_valid).is_some());
        assert!(DateTime::<Utc>::from_timestamp_millis(min_valid - 1).is_none());
        assert!(DateTime::<Utc>::from_timestamp_millis(max_valid).is_some());
        assert!(DateTime::<Utc>::from_timestamp_millis(max_valid + 1).is_none());

        let json = format!(
            r#"{{
                "neg": {{"updatedAt": -1000}},
                "epoch": {{"updatedAt": 0}},
                "min": {{"updatedAt": {min_valid}}},
                "below_min": {{"updatedAt": {}}},
                "max": {{"updatedAt": {max_valid}}},
                "above_max": {{"updatedAt": {}}}
            }}"#,
            min_valid - 1,
            max_valid + 1
        );
        let report = parse(&json, Path::new("sessions.json"), max_valid, None, None).unwrap();
        assert_eq!(report.skipped, 2);
        let keys: Vec<&str> = report
            .sessions
            .iter()
            .map(|s| s.session_key.as_str())
            .collect();
        assert_eq!(keys, ["max", "epoch", "neg", "min"]);
    }

    #[test]
    fn truncates_finite_numbers() {
        for (value, expected) in [
            (1.0, Some(1)),
            (1e3, Some(1000)),
            (1.9, Some(1)),
            (-1.9, Some(-1)),
            (-0.0, Some(0)),
            (-9_223_372_036_854_775_808.0, Some(i64::MIN)),
            (9_223_372_036_854_774_784.0, Some(9_223_372_036_854_774_784)),
            (9_223_372_036_854_775_808.0, None),
            (1e300, None),
            (-1e300, None),
        ] {
            assert_eq!(truncate_to_i64(value), expected, "{value}");
        }

        let report = parse(
            r#"{"a": {"updatedAt": 1.0}, "b": {"updatedAt": 2e3}, "c": {"updatedAt": 1e300}}"#,
            Path::new("sessions.json"),
            10_000,
            None,
            None,
        )
        .unwrap();
        assert_eq!(report.skipped, 1);
        assert_eq!(report.sessions[0].updated_at, "1970-01-01T00:00:02+00:00");
        assert_eq!(
            report.sessions[1].updated_at,
            "1970-01-01T00:00:00.001+00:00"
        );
    }

    #[test]
    fn skips_timestamps_beyond_the_clock_skew_and_reports_their_keys() {
        let mut skipped = Vec::new();
        let report = super::parse(
            r#"{
                "z": {},
                "beyond": {"updatedAt": 1300001},
                "edge": {"updatedAt": 1300000},
                "now": {"updatedAt": 1000000}
            }"#
            .as_bytes(),
            Path::new("sessions.json"),
            1_000_000,
            None,
            None,
            |key| skipped.push(key.to_string()),
        )
        .unwrap();
        assert_eq!(skipped, ["beyond", "z"]);
        assert_eq!(report.skipped, 2);
        let keys: Vec<&str> = report
            .sessions
            .iter()
            .map(|session| session.session_key.as_str())
            .collect();
        assert_eq!(keys, ["edge", "now"]);
        assert!(
            report
                .sessions
                .iter()
                .all(|session| session.last_active == "just now")
        );
    }

    struct Lcg(u64);

    impl Lcg {
        fn next_u64(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0
        }

        fn next_range(&mut self, upper: usize) -> usize {
            (self.next_u64() as usize) % upper
        }
    }

    fn is_forbidden_terminal_char(ch: char) -> bool {
        (ch.is_control() && ch != '\n')
            || matches!(
                ch,
                '\u{061C}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{2069}'
                    | '\u{FEFF}'
            )
    }

    fn is_under_five_minutes(label: &str) -> bool {
        label == "just now"
            || label.ends_with(" second ago")
            || label.ends_with(" seconds ago")
            || matches!(
                label,
                "1 minute ago" | "2 minutes ago" | "3 minutes ago" | "4 minutes ago"
            )
    }

    #[test]
    fn property_invariants_across_deterministic_cases() {
        let mut rng = Lcg(0xC1A0_5C09_E001);
        let alphabet = [
            "a",
            "b",
            "日",
            "\u{202E}",
            "\u{2028}",
            "\u{001B}",
            "\t",
            "\n",
            "agent:",
            "セッション",
        ];

        for case_idx in 0..256 {
            let count = rng.next_range(8);
            let now_ms = 1_700_000_000_000i64 + (rng.next_range(10_000_000) as i64);
            let mut entries = serde_json::Map::new();
            for i in 0..count {
                let parts = 1 + rng.next_range(4);
                let mut key = format!("k{i}:");
                for _ in 0..parts {
                    key.push_str(alphabet[rng.next_range(alphabet.len())]);
                }
                let delta = match rng.next_range(5) {
                    0 => -(rng.next_range(5000) as i64),
                    1 => rng.next_range(ACTIVE_WINDOW_MS as usize) as i64,
                    2 => ACTIVE_WINDOW_MS + (rng.next_range(3_600_000) as i64),
                    3 => ACTIVE_WINDOW_MS,
                    _ => rng.next_range(100_000_000) as i64,
                };
                entries.insert(key, serde_json::json!({"updatedAt": now_ms - delta}));
            }
            let status_filter = match rng.next_range(3) {
                0 => None,
                1 => Some(Status::Active),
                _ => Some(Status::Stopped),
            };
            let limit = match rng.next_range(4) {
                0 => None,
                n => Some(n - 1),
            };
            let json = serde_json::Value::Object(entries).to_string();

            let report = parse(
                &json,
                Path::new("sessions.json"),
                now_ms,
                status_filter,
                limit,
            )
            .unwrap();

            if let Some(limit) = limit {
                assert!(
                    report.sessions.len() <= limit,
                    "case {case_idx}: len {} > limit {limit}",
                    report.sessions.len()
                );
            }

            let mut seen_stopped = false;
            for pair in report.sessions.windows(2) {
                let ta = DateTime::parse_from_rfc3339(&pair[0].updated_at).unwrap();
                let tb = DateTime::parse_from_rfc3339(&pair[1].updated_at).unwrap();
                assert!(
                    ta > tb || (ta == tb && pair[0].session_key <= pair[1].session_key),
                    "case {case_idx}: wrong sort order"
                );
            }
            for s in &report.sessions {
                if s.status == Status::Stopped {
                    seen_stopped = true;
                } else {
                    assert!(!seen_stopped, "case {case_idx}: active after stopped");
                }
                assert_eq!(
                    s.status == Status::Active,
                    is_under_five_minutes(&s.last_active),
                    "case {case_idx}: status {:?} vs last_active {:?}",
                    s.status,
                    s.last_active
                );
                if let Some(filter) = status_filter {
                    assert_eq!(s.status, filter);
                }
            }

            let text_out = render(
                parse(
                    &json,
                    Path::new("sessions.json"),
                    now_ms,
                    status_filter,
                    limit,
                )
                .unwrap(),
                OutputFormat::Text,
            )
            .unwrap();
            assert!(
                !text_out.chars().any(is_forbidden_terminal_char),
                "case {case_idx}: forbidden char in text output: {text_out:?}"
            );

            let table_out = render(
                parse(
                    &json,
                    Path::new("sessions.json"),
                    now_ms,
                    status_filter,
                    limit,
                )
                .unwrap(),
                OutputFormat::Table,
            )
            .unwrap();
            assert!(
                !table_out.chars().any(is_forbidden_terminal_char),
                "case {case_idx}: forbidden char in table output: {table_out:?}"
            );

            let mut block_widths = Vec::new();
            for line in table_out.lines() {
                if line.starts_with("---") && !block_widths.is_empty() {
                    let first = block_widths[0];
                    assert!(
                        block_widths.iter().all(|&w| w == first),
                        "case {case_idx}: inconsistent table block widths: {block_widths:?}\n{table_out}"
                    );
                    block_widths.clear();
                }
                block_widths.push(line.width());
            }
            if !block_widths.is_empty() {
                let first = block_widths[0];
                assert!(
                    block_widths.iter().all(|&w| w == first),
                    "case {case_idx}: inconsistent table block widths: {block_widths:?}\n{table_out}"
                );
            }
        }
    }

    /// The whole-input parse that `read_index` must match, errors included.
    fn read_index_at_once(
        bytes: &[u8],
        max_bytes: u64,
    ) -> std::result::Result<SessionIndex, StreamError> {
        struct Index(SessionIndex);

        impl<'de> de::Deserialize<'de> for Index {
            fn deserialize<D: Deserializer<'de>>(
                deserializer: D,
            ) -> std::result::Result<Self, D::Error> {
                struct IndexVisitor;

                impl<'de> Visitor<'de> for IndexVisitor {
                    type Value = Index;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a JSON object mapping session keys to session entries")
                    }

                    fn visit_map<A: MapAccess<'de>>(
                        self,
                        mut map: A,
                    ) -> std::result::Result<Self::Value, A::Error> {
                        let mut entries = HashMap::new();
                        while let Some((key, entry)) = map.next_entry::<String, SessionEntry>()? {
                            entries.insert(key, entry.0);
                        }
                        Ok(Index(entries))
                    }
                }

                deserializer.deserialize_map(IndexVisitor)
            }
        }

        if bytes.len() as u64 > max_bytes {
            let message = format!("exceeds maximum size of {max_bytes} bytes");
            return Err(StreamError::Read(message));
        }
        let text =
            std::str::from_utf8(bytes).map_err(|error| StreamError::Read(error.to_string()))?;
        serde_json::from_str(text)
            .map(|Index(entries)| entries)
            .map_err(|error| StreamError::Parse(error.to_string()))
    }

    fn assert_matches_whole_parse(bytes: &[u8], max_bytes: u64, windows: &[usize]) {
        let expected = read_index_at_once(bytes, max_bytes);
        for &window in windows {
            assert_eq!(
                read_index(bytes, max_bytes, window),
                expected,
                "window {window}: {:?}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    #[test]
    fn matches_the_whole_parse_wherever_the_window_cuts_the_input() {
        let long_number = format!(r#"{{"a": {{"updatedAt": 1{}e-400}}}}"#, "0".repeat(400));
        let deep = |depth| {
            let (open, close) = ("[".repeat(depth), "]".repeat(depth));
            format!(r#"{{"a": {{"x": {open}{close}, "updatedAt": 1}}, "b": {open}{close}}}"#)
        };
        let deep = [126, 127, 128, 129].map(deep);
        let mut documents: Vec<&[u8]> = vec![
            b"",
            b" \n ",
            b"{}",
            b" {\r\n} \n",
            b"{} x",
            b"{}\n{}",
            b"[1, 2]",
            b"\n \"text \\n value\"",
            b"12345",
            b"-1.5e3 ",
            b"nul",
            b"nulx",
            b"\"open",
            b"{,",
            b"{1: 2}",
            b"{\"a\"}",
            b"{\"a\" 1}",
            b"{\"a\": }",
            b"{\"a\": 1,}",
            b"{\"a\": 1,, \"b\": 2}",
            b"{\"a\": 1 \"b\": 2}",
            b"{\"a\": 1]",
            b"{\"a\": 12x}",
            b"{\"a\": truex}",
            b"{\"a\": 01}",
            b"{\"a\": -}",
            b"{\"a\": 1.}",
            b"{\"a\": {\"updatedAt\": 1e999}}",
            b"{\"a\": {\"updatedAt\": 1e99999999999}, \"b\": 1}",
            b"{\"a\": {\"updatedAt\": 1,}}",
            b"{\"a\": {\n\"updatedAt\": 1\n\"b\": 1}}",
            b"{\"a\n\": 1}",
            b"{\"a\": {\"b\": \"\t\"}}",
            b"{\"\\ud83d\": 1}",
            b"{\"\\ud83d\\ude00\": {\"updated\\u0041t\": 12345}, \"\\x\": 1}",
            b"{\"a\": 12345, \"b\": {\"updatedAt\": 1234567890123}, \"c\": 1.5}\n",
            b"{\"a\": {\"updatedAt\": 1}, \"a\": {\"updatedAt\": 2}, \"b\": [1, {}], \"c\": null}",
            "{\"利用者\": {\"名前\": \"é 😀\",\n \"updatedAt\": 5}}".as_bytes(),
            b"{\"a\": {\"b\": \"\xff\", \"updatedAt\": 5}}",
            b"{\"a\": x, \"b\": \"\xe5\x88\"}",
            b"{\"a\": 1}\xe5\x88",
            long_number.as_bytes(),
        ];
        documents.extend(deep.iter().map(|document| document.as_bytes()));

        let windows: Vec<usize> = (1..=80).chain([WINDOW_BYTES]).collect();
        for document in documents {
            assert_matches_whole_parse(document, 4096, &windows);
            // Cut inputs, and inputs over the limit.
            for length in 0..document.len().min(100) {
                assert_matches_whole_parse(&document[..length], 4096, &[1, 7, 32]);
                assert_matches_whole_parse(document, length as u64, &[1, 7, 32]);
            }
        }
    }

    #[test]
    fn matches_the_whole_parse_after_random_changes() {
        let mut document = String::from("{");
        for index in 0..12 {
            let separator = if index == 0 { "" } else { ",\n" };
            let _ = write!(
                document,
                r#"{separator}"key {index} é": {{"n": [1, -2.5e1, {{}}], "s": "a\"\u00e9\n", "updatedAt": {}}}"#,
                1_700_000_000_000_i64 + index
            );
        }
        document.push('}');
        assert!(read_index(document.as_bytes(), 4096, 64).is_ok());

        let replacements = b"{}[]:,\"\\ \n\t0e-.x\xc3\xa9\xff";
        let mut rng = Lcg(42);
        for _ in 0..3000 {
            let mut bytes = document.clone().into_bytes();
            for _ in 0..=rng.next_range(2) {
                let index = rng.next_range(bytes.len());
                bytes[index] = replacements[rng.next_range(replacements.len())];
            }
            let window = 1 + rng.next_range(300);
            assert_matches_whole_parse(&bytes, 4096, &[window]);
        }
    }

    #[test]
    fn reports_a_read_error_after_a_syntax_error() {
        struct Broken;

        impl Read for Broken {
            fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("broken"))
            }
        }

        let input = (&b"{\"a\": x, \"b\": 1, \"c\": 2"[..]).chain(Broken);
        assert_eq!(
            read_index(input, 4096, 8),
            Err(StreamError::Read("broken".into()))
        );
    }

    #[test]
    fn reads_an_input_in_pieces_no_larger_than_its_members_need() {
        struct Largest<R>(R, usize);

        impl<R: Read> Read for Largest<R> {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                self.1 = self.1.max(buffer.len());
                self.0.read(buffer)
            }
        }

        let mut document = String::from("{");
        for index in 0..5000 {
            let separator = if index == 0 { "" } else { "," };
            let text = "x".repeat(100);
            let _ = write!(
                document,
                r#"{separator}"{index}": {{"text": "{text}", "updatedAt": {index}}}"#
            );
        }
        document.push('}');
        let mut input = Largest(document.as_bytes(), 0);
        let index = read_index(&mut input, 1 << 20, 4096).unwrap();
        assert_eq!(index.len(), 5000);
        assert!(input.1 <= 4096, "read {} bytes at once", input.1);
    }
}
