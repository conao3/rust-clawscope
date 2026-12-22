use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use chrono::{DateTime, Utc};
use clap::ValueEnum;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Serialize;
use unicode_width::UnicodeWidthStr;

use crate::error::{other, target, Result};
use crate::output::{self, sanitize_terminal_text, OutputFormat, Response};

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

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Report {
    sessions: Vec<Summary>,
    #[serde(skip)]
    pub skipped: usize,
}

#[derive(Serialize)]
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
}
