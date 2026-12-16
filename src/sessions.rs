use std::fmt::Write as _;
use std::path::Path;

use chrono::{DateTime, Utc};
use clap::ValueEnum;
use serde::Serialize;
use serde_json::{Map, Value};
use unicode_width::UnicodeWidthStr;

use crate::error::{other, target, Result};
use crate::output::{self, OutputFormat, Response};

const ACTIVE_WINDOW_MS: i64 = 5 * 60 * 1000;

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

pub fn list(path: &Path, status: Option<Status>, limit: Option<usize>) -> Result<Report> {
    let content = std::fs::read_to_string(path).map_err(|error| {
        target(format!(
            "Failed to read sessions file: {}: {error}",
            path.display()
        ))
    })?;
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
    let entries: Map<String, Value> = serde_json::from_str(content)
        .map_err(|error| target(format!("Failed to parse {}: {error}", path.display())))?;
    let total = entries.len();
    let mut skipped = 0;
    let mut sessions = Vec::new();
    for (key, value) in entries {
        let updated_at = value
            .get("updatedAt")
            .and_then(Value::as_i64)
            .and_then(DateTime::<Utc>::from_timestamp_millis);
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
        return Err(target(format!(
            "Failed to parse {}: no valid sessions ({skipped} invalid entries); expected an integer updatedAt timestamp in milliseconds",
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
            if session.session_key.chars().any(char::is_control) {
                let mut key = String::with_capacity(session.session_key.len());
                for ch in session.session_key.chars() {
                    if ch.is_control() {
                        key.extend(ch.escape_default());
                    } else {
                        key.push(ch);
                    }
                }
                session.session_key = key;
            }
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

    let _ = writeln!(out, "{:<width$}  {:<8}  LAST ACTIVE", "SESSION", "STATUS");
    let _ = writeln!(out, "{}", "-".repeat(width + 2 + 8 + 2 + 20));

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
