mod error;
mod grammar;
mod output;
mod sessions;

use clap::{Args, CommandFactory, Parser, Subcommand};
use std::path::PathBuf;

use error::{other, Result};
use output::OutputFormat;
use sessions::Status;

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
    /// Path of the OpenClaw sessions.json (defaults to ~/.openclaw/agents/main/sessions/sessions.json)
    #[arg(long)]
    sessions_file: Option<PathBuf>,
    /// Only include sessions with this status
    #[arg(long, value_enum)]
    status: Option<Status>,
    /// Show at most this many sessions, after filtering and sorting
    #[arg(long)]
    limit: Option<usize>,
}

fn default_sessions_path() -> Result<PathBuf> {
    let home = std::env::var("HOME")
        .map_err(|_| other("HOME is not set; pass --sessions-file".to_string()))?;
    Ok(PathBuf::from(home)
        .join(".openclaw")
        .join("agents")
        .join("main")
        .join("sessions")
        .join("sessions.json"))
}

fn main() {
    let code = match run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("error: {error}");
            error.exit_code()
        }
    };
    std::process::exit(code);
}

fn run() -> Result<()> {
    let mut root = Cli::command();
    root.build();
    let argv = grammar::prepare(&root, std::env::args_os().collect())?;
    let debug = argv.iter().any(|token| token == "--debug");
    if debug {
        eprintln!("debug: argv {:?}", &argv[1..]);
    }

    let cli = match Cli::try_parse_from(&argv) {
        Ok(cli) => cli,
        Err(error) => {
            let code = if error.use_stderr() { 252 } else { 0 };
            let _ = error.print();
            std::process::exit(code);
        }
    };

    let Commands::Session(SessionCommand::List(args)) = cli.command;
    let sessions_path = match args.sessions_file {
        Some(path) => path,
        None => default_sessions_path()?,
    };
    if debug {
        eprintln!("debug: sessions file {}", sessions_path.display());
    }
    let report = sessions::list(&sessions_path, args.status, args.limit)?;
    if report.skipped > 0 {
        eprintln!(
            "warning: skipped {} invalid session {} (expected an integer updatedAt timestamp in milliseconds)",
            report.skipped,
            if report.skipped == 1 { "entry" } else { "entries" },
        );
    }
    print!("{}", sessions::render(report, cli.output)?);
    Ok(())
}
