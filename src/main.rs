use clap::{Args, Command, CommandFactory, Parser, Subcommand};
use std::ffi::OsString;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use clawscope::error::{Result, other};
use clawscope::output::{OutputFormat, sanitize_terminal_text};
use clawscope::sessions::{self, Status};
use clawscope::{agent, grammar};

#[derive(Parser)]
#[command(name = "clawscope", about = "Inspect OpenClaw agent sessions", version)]
struct Cli {
    /// Output format (text prints the session table)
    #[arg(long, global = true, help_heading = "Global Options", value_enum, default_value_t = OutputFormat::Json)]
    output: OutputFormat,
    /// Print debug logs to stderr
    #[arg(long, global = true, help_heading = "Global Options")]
    debug: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inspect OpenClaw sessions
    #[command(subcommand)]
    Session(SessionCommand),
}

#[derive(Subcommand)]
enum SessionCommand {
    /// List OpenClaw sessions with status and last active time
    #[command(name = "list-sessions")]
    List(ListSessionsArgs),
}

#[derive(Args)]
struct ListSessionsArgs {
    /// OpenClaw agent whose ~/.openclaw/agents/<NAME>/sessions/sessions.json is read
    #[arg(long, value_name = "NAME", default_value = agent::DEFAULT, value_parser = agent::parse_name)]
    agent: String,
    /// Path of the OpenClaw sessions.json to read instead of the file of an agent
    #[arg(long, value_hint = clap::ValueHint::FilePath, conflicts_with = "agent")]
    sessions_file: Option<PathBuf>,
    /// Only include sessions with this status
    #[arg(long, value_enum)]
    status: Option<Status>,
    /// Show at most this many sessions, after filtering and sorting
    #[arg(long)]
    limit: Option<usize>,
}

fn agent_sessions_path(agent: &str) -> Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .ok_or_else(|| other("HOME is not set or empty; pass --sessions-file".to_string()))?;
    Ok(agent::sessions_path(&PathBuf::from(home), agent))
}

fn has_debug_flag(root: &Command, raw: &[OsString]) -> bool {
    let mut command = root;
    let mut index = 1;
    while index < raw.len() {
        let token = &raw[index];
        if token == "--" {
            break;
        }
        if token == "--debug" {
            return true;
        }
        if let Some(text) = token.to_str() {
            if let Some(name) = text.strip_prefix("--") {
                if !name.contains('=')
                    && let Some(arg) = command
                        .get_arguments()
                        .find(|arg| arg.get_long() == Some(name))
                    && arg.get_action().takes_values()
                    && index + 1 < raw.len()
                {
                    index += 1;
                }
            } else if !text.starts_with('-')
                && let Some(subcommand) = command.find_subcommand(text)
            {
                command = subcommand;
            }
        }
        index += 1;
    }
    false
}

fn write_stdout(output: &str) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(output.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(other(format!("Failed to write stdout: {error}"))),
    }
}

fn main() {
    let code = match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            error.exit_code()
        }
    };
    std::process::exit(code);
}

fn run() -> Result<i32> {
    let mut root = Cli::command();
    root.build();
    let raw: Vec<OsString> = std::env::args_os().collect();
    if has_debug_flag(&root, &raw) {
        eprintln!("debug: argv {:?}", &raw[1..]);
    }
    let argv = grammar::prepare(&root, raw)?;

    let cli = match Cli::try_parse_from(&argv) {
        Ok(cli) => cli,
        Err(error) => {
            let code = if error.use_stderr() { 252 } else { 0 };
            let _ = error.print();
            return Ok(code);
        }
    };

    let Commands::Session(SessionCommand::List(args)) = cli.command;
    let sessions_path = match args.sessions_file {
        Some(path) => path,
        None => agent_sessions_path(&args.agent)?,
    };
    if cli.debug {
        eprintln!("debug: sessions file {}", sessions_path.display());
    }
    let report = sessions::list(&sessions_path, args.status, args.limit, |key| {
        if cli.debug {
            eprintln!("debug: skipped {}", sanitize_terminal_text(key));
        }
    })?;
    if report.skipped > 0 {
        eprintln!(
            "warning: skipped {} invalid session {} (expected {})",
            report.skipped,
            if report.skipped == 1 {
                "entry"
            } else {
                "entries"
            },
            sessions::EXPECTED_UPDATED_AT,
        );
    }
    let rendered = sessions::render(report, cli.output)?;
    write_stdout(&rendered)?;
    Ok(0)
}
