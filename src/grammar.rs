use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read},
};

use clap::{Arg, Command, ValueHint, builder::ValueRange};

use crate::error::{Result, parameter};

const MAX_PARAMFILE_BYTES: u64 = 1024 * 1024;

pub fn pascal_case(kebab: &str) -> String {
    kebab
        .split('-')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect()
}

fn read_bounded<R: Read>(reader: R, label: &str) -> Result<String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_PARAMFILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            parameter(format!(
                "Error parsing parameter: Unable to load paramfile {label}: {error}"
            ))
        })?;
    if bytes.len() as u64 > MAX_PARAMFILE_BYTES {
        return Err(parameter(format!(
            "Error parsing parameter: Paramfile {label} exceeds maximum size of {MAX_PARAMFILE_BYTES} bytes"
        )));
    }
    let mut content = String::from_utf8(bytes).map_err(|error| {
        parameter(format!(
            "Error parsing parameter: Unable to load paramfile {label}: {error}"
        ))
    })?;
    if content.ends_with('\n') {
        content.pop();
        if content.ends_with('\r') {
            content.pop();
        }
    }
    Ok(content)
}

fn expand_file_value(value: &str) -> Result<String> {
    let Some(path) = value.strip_prefix("file://") else {
        return Ok(value.to_string());
    };
    if path == "/dev/stdin" {
        return read_bounded(io::stdin().lock(), value);
    }
    let file = File::open(path).map_err(|error| {
        parameter(format!(
            "Error parsing parameter: Unable to load paramfile {value}: {error}"
        ))
    })?;
    read_bounded(file, value)
}

fn find_long<'a>(command: &'a Command, name: &str) -> Option<&'a Arg> {
    command
        .get_arguments()
        .find(|arg| arg.get_long() == Some(name))
}

fn value_range(arg: &Arg) -> ValueRange {
    arg.get_num_args().unwrap_or_else(|| {
        if arg.get_action().takes_values() {
            ValueRange::SINGLE
        } else {
            ValueRange::EMPTY
        }
    })
}

fn should_expand_arg(arg: &Arg) -> bool {
    arg.get_value_hint() != ValueHint::FilePath
}

/// Expands `file://` values on known options and rewrites a trailing `help` on an operation into `--help`.
pub fn prepare(root: &Command, raw: Vec<OsString>) -> Result<Vec<String>> {
    let mut argv = Vec::with_capacity(raw.len());
    for token in raw {
        let token = token
            .into_string()
            .map_err(|token| parameter(format!("argument is not UTF-8: {token:?}")))?;
        argv.push(token);
    }

    let mut command = root;
    let mut path = Vec::new();
    let mut index = 1;
    while index < argv.len() {
        let token = argv[index].clone();
        if token == "--" {
            break;
        }
        if let Some(rest) = token.strip_prefix("--") {
            let (name, inline_value) = match rest.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (rest, None),
            };
            let Some(arg) = find_long(command, name) else {
                break;
            };
            if let Some(value) = inline_value {
                if should_expand_arg(arg) {
                    let expanded = expand_file_value(value)?;
                    argv[index] = format!("--{name}={expanded}");
                }
            } else {
                let range = value_range(arg);
                let mut taken = 0;
                while range.takes_values()
                    && index + 1 < argv.len()
                    && taken < range.max_values()
                    && !argv[index + 1].starts_with("--")
                    && (range.min_values() > 0
                        || arg
                            .get_possible_values()
                            .iter()
                            .any(|value| value.matches(&argv[index + 1], false)))
                {
                    index += 1;
                    taken += 1;
                    if should_expand_arg(arg) {
                        argv[index] = expand_file_value(&argv[index])?;
                    }
                }
            }
        } else if token.starts_with('-') && token != "-" {
            // Unknown short option: leave rewriting to clap so it reports exit 252.
            break;
        } else if !token.starts_with('-') {
            if let Some(subcommand) = command.find_subcommand(&token) {
                command = subcommand;
                path.push(token);
            } else if token == "help" && !command.has_subcommands() && !path.is_empty() {
                argv[index] = "--help".to_string();
            }
        }
        index += 1;
    }
    Ok(argv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{ArgAction, ValueHint};

    fn test_command() -> Command {
        Command::new("clawscope")
            .arg(
                Arg::new("output")
                    .long("output")
                    .global(true)
                    .num_args(1)
                    .action(ArgAction::Set),
            )
            .arg(
                Arg::new("debug")
                    .long("debug")
                    .global(true)
                    .action(ArgAction::SetTrue),
            )
            .subcommand(
                Command::new("session").subcommand(
                    Command::new("list-sessions")
                        .arg(
                            Arg::new("sessions-file")
                                .long("sessions-file")
                                .num_args(1)
                                .value_hint(ValueHint::FilePath),
                        )
                        .arg(Arg::new("status").long("status").num_args(1))
                        .arg(Arg::new("limit").long("limit").num_args(1)),
                ),
            )
    }

    fn os_args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn pascal_case_joins_kebab_words() {
        assert_eq!(pascal_case("sessions-file"), "SessionsFile");
        assert_eq!(pascal_case("list-sessions"), "ListSessions");
    }

    #[test]
    fn rewrites_trailing_help_only_without_unknown_flags() {
        let mut root = test_command();
        root.build();

        let rewritten = prepare(
            &root,
            os_args(&["clawscope", "session", "list-sessions", "help"]),
        )
        .unwrap();
        assert_eq!(
            rewritten,
            vec!["clawscope", "session", "list-sessions", "--help"]
        );

        let untouched = prepare(
            &root,
            os_args(&["clawscope", "session", "list-sessions", "--unknown", "help"]),
        )
        .unwrap();
        assert_eq!(
            untouched,
            vec!["clawscope", "session", "list-sessions", "--unknown", "help"]
        );

        let after_double_dash = prepare(
            &root,
            os_args(&[
                "clawscope",
                "session",
                "list-sessions",
                "--",
                "file:///nonexistent",
                "help",
            ]),
        )
        .unwrap();
        assert_eq!(
            after_double_dash,
            vec![
                "clawscope",
                "session",
                "list-sessions",
                "--",
                "file:///nonexistent",
                "help"
            ]
        );
    }

    #[test]
    fn skips_file_expansion_for_filepath_hint_option() {
        let mut root = test_command();
        root.build();

        let argv = prepare(
            &root,
            os_args(&[
                "clawscope",
                "session",
                "list-sessions",
                "--sessions-file",
                "file:///nonexistent",
            ]),
        )
        .unwrap();
        assert_eq!(
            argv,
            vec![
                "clawscope",
                "session",
                "list-sessions",
                "--sessions-file",
                "file:///nonexistent"
            ]
        );
    }

    #[test]
    fn read_bounded_strips_one_trailing_newline_and_enforces_limit() {
        assert_eq!(
            read_bounded("active\n".as_bytes(), "test").unwrap(),
            "active"
        );
        assert_eq!(
            read_bounded("active\r\n".as_bytes(), "test").unwrap(),
            "active"
        );
        assert_eq!(
            read_bounded("active\n\n".as_bytes(), "test").unwrap(),
            "active\n"
        );

        let oversized = vec![b'a'; (MAX_PARAMFILE_BYTES + 1) as usize];
        let err = read_bounded(oversized.as_slice(), "file:///big").unwrap_err();
        assert_eq!(err.exit_code(), 252);
    }
}
