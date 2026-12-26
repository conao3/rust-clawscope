use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::Utc;
use serde_json::{Value, json};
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

    fn write_sessions(&self, contents: Option<&str>) -> PathBuf {
        let path = self.0.join("sessions.json");
        match contents {
            Some(contents) => fs::write(&path, contents).unwrap(),
            None if path.exists() => fs::remove_file(&path).unwrap(),
            None => (),
        }
        path
    }

    fn run(&self, contents: Option<&str>, options: &[&str]) -> Output {
        let path = self.write_sessions(contents);
        Command::new(env!("CARGO_BIN_EXE_clawscope"))
            .env("HOME", &self.0)
            .args(["session", "list-sessions", "--sessions-file"])
            .arg(path)
            .args(options)
            .output()
            .unwrap()
    }

    fn run_raw<I, S>(&self, args: I) -> Output
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        Command::new(env!("CARGO_BIN_EXE_clawscope"))
            .env("HOME", &self.0)
            .args(args)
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
    assert!(
        rows[0]["LastActive"]
            .as_str()
            .unwrap()
            .ends_with(" days ago")
    );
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
fn aligns_wide_text_and_keeps_control_and_bidi_characters_out_of_human_output() {
    let fixture = Fixture::new();
    let controlled_key = "短\u{001b}\n\t\u{202E}\u{2028}\u{009B}";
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
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[1].chars().all(|c| c == '-'));
    let rows = &lines[2..];
    assert!(rows[0].contains(r"短\u{1b}\n\t\u{202e}\u{2028}\u{9b}"));
    let columns: Vec<_> = rows
        .iter()
        .map(|row| row.split_once("stopped").unwrap().0.width())
        .collect();
    assert_eq!(columns[0], columns[1]);
    let max_row_width = rows.iter().map(|row| row.width()).max().unwrap();
    assert_eq!(lines[1].width(), max_row_width);

    let table = fixture.run(Some(&data), &["--output", "table"]);
    assert!(table.status.success());
    let table = String::from_utf8(table.stdout).unwrap();
    assert!(table.contains(r"短\u{1b}\n\t\u{202e}\u{2028}\u{9b}"));
    assert!(!table.contains('\u{001b}'));
    assert!(!table.contains('\u{202E}'));
    assert!(!table.contains('\u{2028}'));
    assert!(!table.contains('\u{009B}'));

    // Regression test for preserve_order: table rows must keep struct field order.
    assert_eq!(table.matches("SessionKey").count(), 1, "{table}");
    let key_pos = table.find("SessionKey").unwrap();
    let status_pos = table.find("Status").unwrap();
    let updated_pos = table.find("UpdatedAt").unwrap();
    let active_pos = table.find("LastActive").unwrap();
    assert!(key_pos < status_pos && status_pos < updated_pos && updated_pos < active_pos);
}

#[test]
fn handles_help_version_and_unknown_flags() {
    let fixture = Fixture::new();
    for args in [
        vec!["help"],
        vec!["session", "help"],
        vec!["session", "list-sessions", "help"],
        vec!["--version"],
    ] {
        let output = fixture.run_raw(args);
        assert_eq!(output.status.code(), Some(0));
        assert!(!output.stdout.is_empty());
    }

    let bare = fixture.run_raw(Vec::<&str>::new());
    assert_eq!(bare.status.code(), Some(252));

    let unknown_help = fixture.run_raw(["session", "list-sessions", "--unknown", "help"]);
    assert_eq!(unknown_help.status.code(), Some(252));

    let sessions_file_help =
        fixture.run_raw(["session", "list-sessions", "--sessions-file", "help"]);
    assert_eq!(sessions_file_help.status.code(), Some(254));
}

#[test]
fn resolves_default_path_and_handles_missing_or_empty_home() {
    let fixture = Fixture::new();
    let default_dir = fixture.0.join(".openclaw/agents/main/sessions");
    fs::create_dir_all(&default_dir).unwrap();
    fs::write(
        default_dir.join("sessions.json"),
        r#"{"agent:default": {"updatedAt": 1000}}"#,
    )
    .unwrap();

    let ok = fixture.run_raw(["session", "list-sessions"]);
    assert_eq!(
        json_stdout(&ok)["Sessions"][0]["SessionKey"],
        "agent:default"
    );

    let empty_home = Command::new(env!("CARGO_BIN_EXE_clawscope"))
        .env("HOME", "")
        .args(["session", "list-sessions"])
        .output()
        .unwrap();
    assert_eq!(empty_home.status.code(), Some(255));
    assert!(String::from_utf8_lossy(&empty_home.stderr).contains("HOME is not set or empty"));

    let unset_home = Command::new(env!("CARGO_BIN_EXE_clawscope"))
        .env_remove("HOME")
        .args(["session", "list-sessions"])
        .output()
        .unwrap();
    assert_eq!(unset_home.status.code(), Some(255));
    assert!(String::from_utf8_lossy(&unset_home.stderr).contains("HOME is not set or empty"));
}

#[test]
fn reads_the_sessions_of_the_selected_agent() {
    let fixture = Fixture::new();
    for agent in ["main", "work"] {
        let dir = fixture.0.join(format!(".openclaw/agents/{agent}/sessions"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("sessions.json"),
            json!({(format!("agent:{agent}")): {"updatedAt": 1000}}).to_string(),
        )
        .unwrap();
    }
    let name_file = fixture.0.join("agent.txt");
    fs::write(&name_file, "work\n").unwrap();
    let name_uri = format!("file://{}", name_file.display());

    for (options, expected) in [
        (vec![], "agent:main"),
        (vec!["--agent", "main"], "agent:main"),
        (vec!["--agent", "work"], "agent:work"),
        (vec!["--agent", name_uri.as_str()], "agent:work"),
    ] {
        let output = fixture.run_raw([vec!["session", "list-sessions"], options].concat());
        assert_eq!(json_stdout(&output)["Sessions"][0]["SessionKey"], expected);
    }

    let missing = fixture.run_raw(["session", "list-sessions", "--agent", "none"]);
    assert_eq!(missing.status.code(), Some(254));

    for name in ["", "..", "../main", "a/b"] {
        let output = fixture.run_raw(["session", "list-sessions", "--agent", name]);
        assert_eq!(output.status.code(), Some(252), "{name:?}");
    }

    let both = fixture.run(Some("{}"), &["--agent", "main"]);
    assert_eq!(both.status.code(), Some(252));
}

#[test]
fn reports_no_sessions_in_every_format() {
    let fixture = Fixture::new();
    let text = fixture.run(Some("{}"), &["--output", "text"]);
    assert_eq!(String::from_utf8(text.stdout).unwrap().lines().count(), 2);

    let table = fixture.run(Some("{}"), &["--output", "table"]);
    assert_eq!(
        String::from_utf8(table.stdout).unwrap(),
        "\
---------------------
|   ListSessions    |
+----------+--------+
| Sessions | (none) |
+----------+--------+
"
    );
}

#[test]
fn names_skipped_sessions_only_with_debug() {
    let fixture = Fixture::new();
    let far_future = Utc::now().timestamp_millis() + 3_600_000;
    let data = json!({
        "agent:valid": {"updatedAt": 1e3},
        "agent:future": {"updatedAt": far_future},
        "agent:bad\u{001b}\u{202E}": {},
    })
    .to_string();

    let quiet = fixture.run(Some(&data), &[]);
    let report = json_stdout(&quiet);
    assert_eq!(report["Sessions"].as_array().unwrap().len(), 1);
    assert_eq!(
        report["Sessions"][0]["UpdatedAt"],
        "1970-01-01T00:00:01+00:00"
    );
    let stderr = String::from_utf8(quiet.stderr).unwrap();
    assert!(stderr.contains("skipped 2 invalid session entries"));
    assert!(!stderr.contains("agent:"));

    let debug = fixture.run(Some(&data), &["--debug"]);
    assert_eq!(json_stdout(&debug), report);
    let stderr = String::from_utf8(debug.stderr).unwrap();
    assert!(
        stderr.contains("debug: skipped agent:bad\\u{1b}\\u{202e}\ndebug: skipped agent:future\n")
    );

    let none_valid = fixture.run(Some(r#"{"agent:bad": {}}"#), &["--debug"]);
    assert_eq!(none_valid.status.code(), Some(254));
    assert!(String::from_utf8_lossy(&none_valid.stderr).contains("debug: skipped agent:bad\n"));
}

#[test]
fn expands_paramfiles_and_stdin_with_safety_boundaries() {
    let fixture = Fixture::new();
    let recent = Utc::now().timestamp_millis();
    let sessions = fixture.write_sessions(Some(
        &json!({
            "agent:active": {"updatedAt": recent},
            "agent:stopped": {"updatedAt": 0},
        })
        .to_string(),
    ));

    let status_file = fixture.0.join("status.txt");
    fs::write(&status_file, "active\n").unwrap();
    let status_uri = format!("file://{}", status_file.display());

    let by_arg = fixture.run_raw([
        "session".to_string(),
        "list-sessions".to_string(),
        "--sessions-file".to_string(),
        sessions.display().to_string(),
        "--status".to_string(),
        status_uri.clone(),
    ]);
    assert_eq!(
        json_stdout(&by_arg)["Sessions"][0]["SessionKey"],
        "agent:active"
    );

    let by_eq = fixture.run_raw([
        "session".to_string(),
        "list-sessions".to_string(),
        "--sessions-file".to_string(),
        sessions.display().to_string(),
        format!("--status={status_uri}"),
    ]);
    assert_eq!(
        json_stdout(&by_eq)["Sessions"][0]["SessionKey"],
        "agent:active"
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_clawscope"))
        .env("HOME", &fixture.0)
        .args(["session", "list-sessions", "--sessions-file"])
        .arg(&sessions)
        .args(["--status", "file:///dev/stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"stopped\n").unwrap();
    let from_stdin = child.wait_with_output().unwrap();
    assert_eq!(
        json_stdout(&from_stdin)["Sessions"][0]["SessionKey"],
        "agent:stopped"
    );

    // --sessions-file has ValueHint::FilePath and must not expand file://.
    let no_expand_file = fixture.run_raw([
        "session",
        "list-sessions",
        "--sessions-file",
        "file:///nonexistent",
    ]);
    assert_eq!(no_expand_file.status.code(), Some(254));

    // Arguments after -- must not expand file://.
    let after_dd = fixture.run_raw(["session", "list-sessions", "--", "file:///nonexistent"]);
    assert_eq!(after_dd.status.code(), Some(252));

    let missing_param = fixture.run_raw([
        "session",
        "list-sessions",
        "--sessions-file",
        sessions.to_str().unwrap(),
        "--status",
        "file:///nonexistent-paramfile",
    ]);
    assert_eq!(missing_param.status.code(), Some(252));

    let oversized = fixture.0.join("oversized.txt");
    fs::write(&oversized, vec![b'a'; 1024 * 1024 + 1]).unwrap();
    let oversized_out = fixture.run_raw([
        "session".to_string(),
        "list-sessions".to_string(),
        "--sessions-file".to_string(),
        sessions.display().to_string(),
        "--status".to_string(),
        format!("file://{}", oversized.display()),
    ]);
    assert_eq!(oversized_out.status.code(), Some(252));
}

#[test]
fn debug_logs_raw_argv_without_exposing_expanded_values() {
    let fixture = Fixture::new();
    let sessions = fixture.write_sessions(Some(r#"{"agent:a":{"updatedAt":0}}"#));
    let secret_file = fixture.0.join("limit.txt");
    fs::write(&secret_file, "1\n").unwrap();
    let limit_uri = format!("file://{}", secret_file.display());

    let debug_out = fixture.run_raw([
        "--debug".to_string(),
        "session".to_string(),
        "list-sessions".to_string(),
        "--sessions-file".to_string(),
        sessions.display().to_string(),
        "--limit".to_string(),
        limit_uri.clone(),
    ]);
    assert!(debug_out.status.success());
    let stderr = String::from_utf8(debug_out.stderr).unwrap();
    assert!(stderr.contains("debug: argv"));
    assert!(stderr.contains("file://"));
    assert!(stderr.contains("debug: sessions file"));

    let false_positive =
        fixture.run_raw(["session", "list-sessions", "--sessions-file", "--debug"]);
    assert_eq!(false_positive.status.code(), Some(252));
    let fp_stderr = String::from_utf8(false_positive.stderr).unwrap();
    assert!(!fp_stderr.contains("debug: argv"));
}

#[test]
fn exits_zero_on_broken_pipe() {
    let fixture = Fixture::new();
    let sessions = fixture.write_sessions(Some(r#"{"agent:a":{"updatedAt":0}}"#));

    let mut child = Command::new(env!("CARGO_BIN_EXE_clawscope"))
        .env("HOME", &fixture.0)
        .args(["session", "list-sessions", "--sessions-file"])
        .arg(&sessions)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
}

#[cfg(unix)]
#[test]
fn rejects_non_utf8_arguments_with_exit_252() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let fixture = Fixture::new();
    let bad = OsString::from_vec(vec![0xFF, 0xFE]);
    let output = Command::new(env!("CARGO_BIN_EXE_clawscope"))
        .env("HOME", &fixture.0)
        .args(["session", "list-sessions", "--status"])
        .arg(bad)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(252));
}

#[test]
fn sessions_size_limit_takes_precedence_over_invalid_input() {
    let fixture = Fixture::new();
    let path = fixture.write_sessions(Some("{}"));
    let run = || {
        fixture.run_raw([
            OsStr::new("session"),
            OsStr::new("list-sessions"),
            OsStr::new("--sessions-file"),
            path.as_os_str(),
        ])
    };
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    let cap = 64 * 1024 * 1024;
    file.set_len(cap).unwrap();
    let at_limit = run();
    assert_eq!(at_limit.status.code(), Some(254));
    assert!(String::from_utf8_lossy(&at_limit.stderr).contains("Failed to parse"));
    file.write_all(&[0xff]).unwrap();
    let oversized = run();
    assert_eq!(oversized.status.code(), Some(254));
    assert!(
        String::from_utf8_lossy(&oversized.stderr)
            .contains("exceeds maximum size of 67108864 bytes")
    );
}

#[test]
fn sessions_validate_utf8_in_ignored_fields_and_after_syntax_errors() {
    let fixture = Fixture::new();
    let path = fixture.0.join("sessions.json");
    for bytes in [
        b"{\"a\":{\"updatedAt\":1,\"ignored\":\"\xff\"}}".as_slice(),
        b"!\xf0\x90",
    ] {
        fs::write(&path, bytes).unwrap();
        let out = fixture.run_raw([
            OsStr::new("session"),
            OsStr::new("list-sessions"),
            OsStr::new("--sessions-file"),
            path.as_os_str(),
        ]);
        assert_eq!(out.status.code(), Some(254));
        let error = str::from_utf8(bytes).unwrap_err().to_string();
        assert!(String::from_utf8_lossy(&out.stderr).contains(&error));
    }
}
