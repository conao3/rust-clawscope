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

use crate::error::{Result, other, target};
use crate::output::{self, OutputFormat, Response, sanitize_terminal_text};

const ACTIVE_WINDOW_MS: i64 = 5 * 60 * 1000;
const MAX_SESSIONS_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Stopped,
}

impl Status {
    fn from_age(age_ms: i64) -> Self {
        if age_ms < ACTIVE_WINDOW_MS {
            Self::Active
        } else {
            Self::Stopped
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Stopped => "stopped",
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

            fn visit_f64<E: de::Error>(self, _value: f64) -> std::result::Result<Self::Value, E> {
                Ok(OptionalUpdatedAt(None))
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
                while let Some(key) = map.next_key::<String>()? {
                    if key == "updatedAt" {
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

struct SessionIndex(HashMap<String, Option<DateTime<Utc>>>);

impl<'de> de::Deserialize<'de> for SessionIndex {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct IndexVisitor;

        impl<'de> Visitor<'de> for IndexVisitor {
            type Value = SessionIndex;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object mapping session keys to session entries")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut entries = HashMap::new();
                while let Some((key, entry)) = map.next_entry::<String, SessionEntry>()? {
                    // Duplicate keys follow last-write-wins semantics before counting skipped entries.
                    entries.insert(key, entry.0);
                }
                Ok(SessionIndex(entries))
            }
        }

        deserializer.deserialize_map(IndexVisitor)
    }
}

fn read_sessions_file(path: &Path) -> Result<String> {
    let file = File::open(path).map_err(|error| {
        target(format!(
            "Failed to read sessions file: {}: {error}",
            path.display()
        ))
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_SESSIONS_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            target(format!(
                "Failed to read sessions file: {}: {error}",
                path.display()
            ))
        })?;
    if bytes.len() as u64 > MAX_SESSIONS_FILE_BYTES {
        return Err(target(format!(
            "Failed to read sessions file: {}: exceeds maximum size of {MAX_SESSIONS_FILE_BYTES} bytes",
            path.display()
        )));
    }
    String::from_utf8(bytes).map_err(|error| {
        target(format!(
            "Failed to read sessions file: {}: {error}",
            path.display()
        ))
    })
}

pub fn list(path: &Path, status: Option<Status>, limit: Option<usize>) -> Result<Report> {
    let content = read_sessions_file(path)?;
    parse(&content, path, Utc::now().timestamp_millis(), status, limit)
}

fn parse(
    content: &str,
    path: &Path,
    now_ms: i64,
    status_filter: Option<Status>,
    limit: Option<usize>,
) -> Result<Report> {
    // The whole index must be a JSON object, but a bad entry should not hide valid ones.
    let SessionIndex(entries) = serde_json::from_str(content)
        .map_err(|error| target(format!("Failed to parse {}: {error}", path.display())))?;
    let total = entries.len();
    let mut skipped = 0;
    let mut sessions = Vec::new();
    for (key, updated_at) in entries {
        let Some(updated_at) = updated_at else {
            skipped += 1;
            continue;
        };
        let age_ms = now_ms.saturating_sub(updated_at.timestamp_millis());
        let status = Status::from_age(age_ms);
        if status_filter.is_none() || status_filter == Some(status) {
            sessions.push((updated_at, key, status, age_ms));
        }
    }

    if total != 0 && skipped == total {
        let noun = if skipped == 1 { "entry" } else { "entries" };
        return Err(target(format!(
            "Failed to parse {}: no valid sessions ({skipped} invalid {noun}); expected an integer updatedAt timestamp in milliseconds",
            path.display()
        )));
    }

    // With a shared clock, newest first also puts every active entry before stopped entries.
    sessions.sort_unstable_by(|(time_a, key_a, ..), (time_b, key_b, ..)| {
        time_b.cmp(time_a).then_with(|| key_a.cmp(key_b))
    });
    if let Some(limit) = limit {
        sessions.truncate(limit);
    }

    Ok(Report {
        sessions: sessions
            .into_iter()
            .map(|(updated_at, session_key, status, age_ms)| Summary {
                session_key,
                status,
                updated_at: updated_at.to_rfc3339(),
                last_active: relative_time(age_ms),
            })
            .collect(),
        skipped,
    })
}

fn relative_time(age_ms: i64) -> String {
    let seconds = age_ms / 1000;
    let (count, unit) = match seconds {
        ..=5 => return "just now".to_string(),
        6..=59 => (seconds, "second"),
        60..=3599 => (seconds / 60, "minute"),
        3600..=86399 => (seconds / 3600, "hour"),
        _ => (seconds / 86400, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

pub fn render(mut report: Report, format: OutputFormat) -> Result<String> {
    if format != OutputFormat::Json {
        for session in &mut report.sessions {
            session.session_key = sanitize_terminal_text(&session.session_key).into_owned();
        }
    }

    let text = (format == OutputFormat::Text).then(|| render_text(&report));
    let value = serde_json::to_value(report).map_err(|error| other(error.to_string()))?;
    output::render(
        &crate::grammar::pascal_case("list-sessions"),
        Response { value, text },
        format,
    )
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
            assert_eq!(relative_time(age_ms), expected);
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
        let report = parse(&json, Path::new("sessions.json"), 1_000, None, None).unwrap();
        assert_eq!(report.skipped, 2);
        let keys: Vec<&str> = report
            .sessions
            .iter()
            .map(|s| s.session_key.as_str())
            .collect();
        assert_eq!(keys, ["max", "epoch", "neg", "min"]);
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
}
