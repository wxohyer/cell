//! CLI syntax only. Parsing never opens a file, connects to a Host, or executes a request.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
pub const MAX_TIMEOUT_MS: u64 = 30_000;

pub const HELP: &str = "Cell Editor CLI — connect to an existing GUI session

Usage:
  cell_editor_cli [--json] [--instance ID] COMMAND [OPTIONS]

Commands:
  instances                  List running Editor instances
  attach                     Inspect the selected connection
  project info               Read current project state
  capabilities               Discover the selected Host's capabilities
  asset list                 Query authorized assets (JSON input)
  document query             Query a domain document (JSON input)
  document discover          Discover domain operations (JSON input)
  project entrypoint         Query a project entrypoint (JSON input)
  entrypoint                 Alias for project entrypoint
  operation get ID           Observe one original operation receipt
  operation wait ID          Wait for the original operation receipt
  command prepare            Prepare a checked project command (JSON input)
  command apply [HANDLE]     Apply an opaque plan with its original context (JSON input)
  project save               Save through the selected session (JSON input)
  document save              Save one document through the session (JSON input)
  history undo               Undo through the selected session (JSON input)
  history redo               Redo through the selected session (JSON input)
  request                    Read one typed read/checked-author Request
  help, --help, -h           Show help without connecting
  version, --version, -V     Show version without connecting

Options (separate option and value with a space):
  --json                     Structured output; logs remain on stderr
  --instance ID              Select an exact Editor startup ID
  --file PATH                JSON input file; '-' means stdin (default)
  --timeout-ms N             Wait budget, 0..30000 ms (default: 30000)
  --no-wait                  Return the original operation receipt without waiting

--json and --instance may appear before or after the command. --file and
--no-wait are available only for JSON-input commands. --timeout-ms is available
for those commands or operation wait, and cannot be combined with --no-wait.
Input paths retain the operating system's native path encoding.

C2 does not open projects or start a headless service. --project, --session,
session serve, preview perform, and MCP are not available. Authoring commands
require the original query context and a Host declaring strict_author_context.
Prepare/save/history retain the original expected_revision field. Apply takes
{expected_context} with HANDLE, or {prepared,expected_context} without HANDLE.
The CLI never supplies a missing context or falls back to legacy writes.
Pending/Unknown receipts are not completed edits; query the original operation,
never replay it or acknowledge it automatically. A wait timeout or --no-wait
with a pending receipt returns the undetermined-result exit code (7).
";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CliArgs {
    pub json: bool,
    pub instance: Option<String>,
    pub command: Command,
    pub input: InputSource,
    pub timeout_ms: u64,
    pub no_wait: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InputSource {
    Stdin,
    File(PathBuf),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    Help,
    Version,
    Instances,
    Attach,
    ProjectInfo,
    Capabilities,
    AssetList,
    DocumentQuery,
    DocumentDiscover,
    Entrypoint,
    CommandPrepare,
    CommandApply { prepared: Option<String> },
    ProjectSave,
    DocumentSave,
    HistoryUndo,
    HistoryRedo,
    OperationGet { operation: String },
    OperationWait { operation: String },
    Request,
}

impl Command {
    pub fn accepts_input(&self) -> bool {
        matches!(
            self,
            Self::AssetList
                | Self::DocumentQuery
                | Self::DocumentDiscover
                | Self::Entrypoint
                | Self::Request
                | Self::CommandPrepare
                | Self::CommandApply { .. }
                | Self::ProjectSave
                | Self::DocumentSave
                | Self::HistoryUndo
                | Self::HistoryRedo
        )
    }

    fn accepts_timeout(&self) -> bool {
        self.accepts_input() || matches!(self, Self::OperationWait { .. })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseErrorKind {
    InvalidArguments,
    Unavailable,
}

impl ParseErrorKind {
    pub const fn exit_code(self) -> i32 {
        match self {
            Self::InvalidArguments => 2,
            Self::Unavailable => 5,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub message: String,
}

impl ParseError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            kind: ParseErrorKind::InvalidArguments,
            message: message.into(),
        }
    }

    fn unavailable(message: impl Into<String>) -> Self {
        Self {
            kind: ParseErrorKind::Unavailable,
            message: message.into(),
        }
    }

    pub const fn exit_code(&self) -> i32 {
        self.kind.exit_code()
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ParseError {}

/// Parse arguments after argv[0], retaining file paths as native `OsString`s.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<CliArgs, ParseError> {
    let mut args = args.into_iter();
    let mut json = false;
    let mut instance = None;
    let mut input = None;
    let mut timeout_ms = None;
    let mut no_wait = false;
    let mut help = false;
    let mut version = false;
    let mut words = Vec::new();

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--json") => set_flag(&mut json, "--json")?,
            Some("--instance") => {
                if instance.is_some() {
                    return Err(ParseError::invalid("--instance may be specified only once"));
                }
                instance = Some(text_value(&mut args, "--instance")?);
            }
            Some("--file") => {
                if input.is_some() {
                    return Err(ParseError::invalid("--file may be specified only once"));
                }
                let path = option_value(&mut args, "--file", true)?;
                input = Some(if path == "-" {
                    InputSource::Stdin
                } else {
                    InputSource::File(PathBuf::from(path))
                });
            }
            Some("--timeout-ms") => {
                if timeout_ms.is_some() {
                    return Err(ParseError::invalid(
                        "--timeout-ms may be specified only once",
                    ));
                }
                let value = text_value(&mut args, "--timeout-ms")?;
                if !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(ParseError::invalid(
                        "--timeout-ms requires an integer from 0 to 30000",
                    ));
                }
                timeout_ms = Some(
                    value
                        .parse::<u64>()
                        .ok()
                        .filter(|value| *value <= MAX_TIMEOUT_MS)
                        .ok_or_else(|| {
                            ParseError::invalid("--timeout-ms must be between 0 and 30000")
                        })?,
                );
            }
            Some("--no-wait") => set_flag(&mut no_wait, "--no-wait")?,
            Some("--help" | "-h") => set_flag(&mut help, "--help")?,
            Some("--version" | "-V") => set_flag(&mut version, "--version")?,
            Some("--project" | "--session") => {
                return Err(ParseError::unavailable(
                    "C2 only connects to a running GUI with --instance; --project and --session are not available",
                ));
            }
            Some(value) if value.starts_with("--project=") || value.starts_with("--session=") => {
                return Err(ParseError::unavailable(
                    "C2 does not open projects or connect to headless sessions",
                ));
            }
            _ if arg.as_encoded_bytes().starts_with(b"-") => {
                // The command itself is unavailable; do not reinterpret its
                // future options (for example `session serve --write`) as a
                // current command or give it a dispatchable fallback.
                if let Err(error) = parse_command(&words)
                    && error.kind == ParseErrorKind::Unavailable
                {
                    return Err(error);
                }
                return Err(ParseError::invalid(format!(
                    "unknown option {}; use --help (option values use a separate argument)",
                    arg.to_string_lossy()
                )));
            }
            _ => {
                let word = arg.into_string().map_err(|_| {
                    ParseError::invalid("command names and operation IDs must be valid UTF-8")
                })?;
                if word.is_empty() {
                    return Err(ParseError::invalid("empty command argument"));
                }
                words.push(word);
            }
        }
    }

    if help && version {
        return Err(ParseError::invalid(
            "--help and --version cannot be combined",
        ));
    }
    if version && !words.is_empty() {
        return Err(ParseError::invalid(
            "--version cannot be combined with a command",
        ));
    }
    let mut command = if version {
        Command::Version
    } else {
        parse_command(&words)?
    };
    if help {
        command = Command::Help;
    }

    if input.is_some() && !command.accepts_input() {
        return Err(ParseError::invalid(
            "--file is only available for JSON-input commands",
        ));
    }
    if no_wait && !command.accepts_input() {
        return Err(ParseError::invalid(
            "--no-wait is only available for JSON-input commands that may return an operation",
        ));
    }
    if timeout_ms.is_some() && !command.accepts_timeout() {
        return Err(ParseError::invalid(
            "--timeout-ms is only available for JSON-input commands or operation wait",
        ));
    }
    if no_wait && timeout_ms.is_some() {
        return Err(ParseError::invalid(
            "--no-wait and --timeout-ms cannot be combined",
        ));
    }
    if instance.is_some() && matches!(command, Command::Instances) {
        return Err(ParseError::invalid(
            "instances lists all instances and does not accept --instance",
        ));
    }
    if words.is_empty() && !help && !version && instance.is_some() {
        return Err(ParseError::invalid(
            "a command is required after --instance",
        ));
    }

    Ok(CliArgs {
        json,
        instance,
        command,
        input: input.unwrap_or(InputSource::Stdin),
        timeout_ms: timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        no_wait,
    })
}

fn set_flag(seen: &mut bool, name: &str) -> Result<(), ParseError> {
    if *seen {
        return Err(ParseError::invalid(format!(
            "{name} may be specified only once"
        )));
    }
    *seen = true;
    Ok(())
}

fn option_value(
    args: &mut impl Iterator<Item = OsString>,
    name: &str,
    allow_stdin: bool,
) -> Result<OsString, ParseError> {
    let value = args
        .next()
        .ok_or_else(|| ParseError::invalid(format!("{name} requires a value")))?;
    if value.is_empty()
        || (value.as_encoded_bytes().starts_with(b"-") && !(allow_stdin && value == "-"))
    {
        return Err(ParseError::invalid(format!(
            "{name} requires a value; prefix a path beginning with '-' with './'"
        )));
    }
    Ok(value)
}

fn text_value(args: &mut impl Iterator<Item = OsString>, name: &str) -> Result<String, ParseError> {
    option_value(args, name, false)?
        .into_string()
        .map_err(|_| ParseError::invalid(format!("{name} requires valid UTF-8")))
}

fn parse_command(words: &[String]) -> Result<Command, ParseError> {
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let command = match words.as_slice() {
        [] | ["help"] => Command::Help,
        ["version"] => Command::Version,
        ["instances"] => Command::Instances,
        ["attach"] => Command::Attach,
        ["project", "info"] => Command::ProjectInfo,
        ["capabilities"] => Command::Capabilities,
        ["asset", "list"] => Command::AssetList,
        ["document", "query"] => Command::DocumentQuery,
        ["document", "discover"] => Command::DocumentDiscover,
        ["project", "entrypoint"] | ["entrypoint"] => Command::Entrypoint,
        ["operation", "get", operation] => Command::OperationGet {
            operation: (*operation).to_owned(),
        },
        ["operation", "wait", operation] => Command::OperationWait {
            operation: (*operation).to_owned(),
        },
        ["request"] => Command::Request,
        ["command", "prepare"] => Command::CommandPrepare,
        ["command", "apply"] => Command::CommandApply { prepared: None },
        ["command", "apply", prepared] => Command::CommandApply {
            prepared: Some((*prepared).to_owned()),
        },
        ["project", "save"] => Command::ProjectSave,
        ["document", "save"] => Command::DocumentSave,
        ["history", "undo"] => Command::HistoryUndo,
        ["history", "redo"] => Command::HistoryRedo,
        [
            "session" | "headless" | "mcp" | "run" | "export" | "render" | "preview",
            ..,
        ]
        | [
            "prepare" | "apply" | "save" | "saveall" | "undo" | "redo" | "history" | "ack",
            ..,
        ]
        | ["command", "prepare" | "apply", ..]
        | [
            "project",
            "create" | "open" | "save" | "close" | "import" | "export",
            ..,
        ]
        | ["document", "save" | "edit", ..]
        | [
            "asset",
            "create" | "delete" | "rename" | "move" | "import" | "export",
            ..,
        ]
        | ["operation", "ack" | "cancel", ..]
        | ["batch", ..] => {
            return Err(ParseError::unavailable(
                "this command is not available in C2; use connection, read-only queries or checked authoring commands",
            ));
        }
        ["operation", "get" | "wait"] => {
            return Err(ParseError::invalid("operation get/wait requires an ID"));
        }
        _ => {
            return Err(ParseError::invalid(
                "unknown command or unexpected arguments; use --help",
            ));
        }
    };
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(values: &[&str]) -> Result<CliArgs, ParseError> {
        parse(values.iter().map(OsString::from))
    }

    #[test]
    fn selectors_and_flags_preserve_the_same_command_in_either_position() {
        let before = arguments(&["--json", "--instance", "editor-a", "project", "info"]).unwrap();
        let after = arguments(&["project", "--json", "info", "--instance", "editor-a"]).unwrap();
        assert_eq!(before, after);
        assert_eq!(before.command, Command::ProjectInfo);
        assert_eq!(before.instance.as_deref(), Some("editor-a"));
    }

    #[test]
    fn unavailable_modes_never_produce_dispatchable_arguments() {
        for input in [
            vec!["--project", "Project.cell", "project", "info"],
            vec!["--session", "headless-a", "project", "info"],
            vec!["session", "serve", "--project", "Project.cell"],
            vec!["session", "serve", "--write"],
            vec!["preview", "perform"],
            vec!["mcp"],
        ] {
            let error = arguments(&input).unwrap_err();
            assert_eq!(error.kind, ParseErrorKind::Unavailable, "{input:?}");
            assert_eq!(error.exit_code(), 5);
        }
    }

    #[test]
    fn checked_authoring_commands_require_json_input_but_retain_optional_plan_handle() {
        for (words, expected) in [
            (vec!["command", "prepare"], Command::CommandPrepare),
            (vec!["project", "save"], Command::ProjectSave),
            (vec!["document", "save"], Command::DocumentSave),
            (vec!["history", "undo"], Command::HistoryUndo),
            (vec!["history", "redo"], Command::HistoryRedo),
        ] {
            let parsed = arguments(&words).unwrap();
            assert_eq!(parsed.command, expected);
            assert!(parsed.command.accepts_input());
        }
        let parsed = arguments(&[
            "command",
            "apply",
            "opaque-plan",
            "--file",
            "-",
            "--no-wait",
        ])
        .unwrap();
        assert_eq!(
            parsed.command,
            Command::CommandApply {
                prepared: Some("opaque-plan".into())
            }
        );
        assert!(parsed.no_wait);
    }

    #[test]
    fn input_and_wait_controls_are_validated_before_dispatch() {
        let query = arguments(&["asset", "list", "--file", "-", "--no-wait"]).unwrap();
        assert_eq!(query.input, InputSource::Stdin);
        assert!(query.no_wait);
        let wait = arguments(&["--timeout-ms", "0", "operation", "wait", "op-1"]).unwrap();
        assert_eq!(wait.timeout_ms, 0);
        for input in [
            vec!["asset", "list", "--timeout-ms", "30001"],
            vec!["asset", "list", "--timeout-ms", "+1"],
            vec!["asset", "list", "--timeout-ms", "1.5"],
            vec!["request", "--no-wait", "--timeout-ms", "0"],
            vec!["operation", "wait", "op-1", "--no-wait"],
            vec!["operation", "get", "op-1", "--timeout-ms", "1"],
            vec!["project", "info", "--file", "request.json"],
            vec!["instances", "--instance", "editor-a"],
            vec!["request", "--file", "--json"],
            vec!["--instance", "a", "attach", "--instance", "a"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_paths_retain_non_utf8_native_bytes() {
        use std::os::unix::ffi::OsStringExt;
        let path = OsString::from_vec(b"/project/inputs/\xff-request.json".to_vec());
        let parsed = parse([
            OsString::from("request"),
            OsString::from("--file"),
            path.clone(),
        ])
        .unwrap();
        assert_eq!(parsed.input, InputSource::File(PathBuf::from(path)));
    }
}
