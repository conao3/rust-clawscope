use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::Utc;
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        loop {
            let dir = base.join(format!(
                "clawscope-cli-{}-{}",
                std::process::id(),
                NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("failed to create CLI test fixture: {error}"),
            }
        }
    }

    fn run(&self, contents: Option<&str>, options: &[&str]) -> Output {
        let path = self.0.join("sessions.json");
        match contents {
            Some(contents) => fs::write(&path, contents).unwrap(),
            None if path.exists() => fs::remove_file(&path).unwrap(),
            None => (),
        }
        Command::new(env!("CARGO_BIN_EXE_clawscope"))
            .env("HOME", &self.0)
            .args(["session", "list-sessions", "--sessions-file"])
            .arg(path)
            .args(options)
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn json_stdout(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn recovers_valid_sessions_and_warns_on_stderr_only() {
    let fixture = Fixture::new();
    let output = fixture.run(
        Some(
            r#"{
                "agent:valid": {"updatedAt": 0, "futureField": {"x": 1}},
                "agent:partial": {},
                "agent:string": {"updatedAt": "0"},
                "agent:null": null,
                "agent:array": [0],
                "agent:range": {"updatedAt": -9223372036854775808}
            }"#,
        ),
        &[],
    );
    let report = json_stdout(&output);
    assert_eq!(report.as_object().unwrap().len(), 1);
    let rows = report["Sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].as_object().unwrap().len(), 4);
    assert_eq!(rows[0]["SessionKey"], "agent:valid");
    assert_eq!(rows[0]["Status"], "stopped");
    assert_eq!(rows[0]["UpdatedAt"], "1970-01-01T00:00:00+00:00");
    assert!(rows[0]["LastActive"]
        .as_str()
        .unwrap()
        .ends_with(" days ago"));
    let warning = String::from_utf8(output.stderr).unwrap();
    assert!(warning.contains("skipped 5 invalid session entries"));
    assert!(!warning.contains("agent:partial"));
}

#[test]
fn filters_by_status_before_limiting_the_sorted_results() {
    let fixture = Fixture::new();
    let recent = Utc::now().timestamp_millis();
    let data = json!({
        "agent:older": {"updatedAt": 0},
        "agent:recent": {"updatedAt": recent},
        "agent:newer": {"updatedAt": 10_000},
        "agent:tied": {"updatedAt": 10_000},
    })
    .to_string();

    let stopped = fixture.run(Some(&data), &["--status=stopped", "--limit", "1"]);
    let stopped = json_stdout(&stopped);
    assert_eq!(stopped["Sessions"].as_array().unwrap().len(), 1);
    assert_eq!(stopped["Sessions"][0]["SessionKey"], "agent:newer");

    let active = fixture.run(Some(&data), &["--status", "active"]);
    let active = json_stdout(&active);
    assert_eq!(active["Sessions"].as_array().unwrap().len(), 1);
    assert_eq!(active["Sessions"][0]["SessionKey"], "agent:recent");

    let zero = fixture.run(Some(&data), &["--limit=0"]);
    assert_eq!(json_stdout(&zero), json!({"Sessions": []}));

    let no_matches = fixture.run(
        Some(r#"{"agent:old":{"updatedAt":0}}"#),
        &["--status=active"],
    );
    assert_eq!(json_stdout(&no_matches), json!({"Sessions": []}));
    assert!(no_matches.stderr.is_empty());
}

#[test]
fn rejects_bad_inputs_with_the_established_exit_codes() {
    let fixture = Fixture::new();
    for payload in [
        None,
        Some("null"),
        Some("[]"),
        Some(r#"{"agent:partial":{"updatedAt":"#),
        Some(r#"{"agent:partial":{}}"#),
        Some(r#"{}{}"#),
    ] {
        let output = fixture.run(payload, &[]);
        assert_eq!(output.status.code(), Some(254), "{payload:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("error: "));
    }

    for options in [
        ["--status", "unknown"],
        ["--limit", "invalid"],
        ["--limit", "-1"],
    ] {
        let output = fixture.run(Some("{}"), &options);
        assert_eq!(output.status.code(), Some(252));
        assert!(output.stdout.is_empty());
    }

    let empty = fixture.run(Some("{}"), &[]);
    assert_eq!(json_stdout(&empty), json!({"Sessions": []}));
    assert!(empty.stderr.is_empty());
}

#[test]
fn aligns_wide_text_and_keeps_control_characters_out_of_human_output() {
    let fixture = Fixture::new();
    let controlled_key = "短\u{001b}\n\t";
    let data = json!({
        "agent:日本語のセッション": {"updatedAt": 0},
        (controlled_key): {"updatedAt": 1},
    })
    .to_string();

    let raw = fixture.run(Some(&data), &[]);
    assert_eq!(
        json_stdout(&raw)["Sessions"][0]["SessionKey"],
        controlled_key
    );

    let text = fixture.run(Some(&data), &["--output", "text"]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    let rows: Vec<_> = text.lines().skip(2).collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].contains(r"短\u{1b}\n\t"));
    let columns: Vec<_> = rows
        .iter()
        .map(|row| row.split_once("stopped").unwrap().0.width())
        .collect();
    assert_eq!(columns[0], columns[1]);

    let table = fixture.run(Some(&data), &["--output", "table"]);
    assert!(table.status.success());
    let table = String::from_utf8(table.stdout).unwrap();
    assert!(table.contains(r"短\u{1b}\n\t"));
    assert!(!table.contains('\u{001b}'));
}
