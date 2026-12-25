//! CLI argument parsing, error types, and URL validation for `aether`.

use aether_pilot::checkpoints::{CheckpointError, RiskTier};
use std::fmt;
use std::path::{Path, PathBuf};
use url::Url;

/// Parsed `aether` CLI invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliInvocation {
    /// Optional path to a JSON browser state snapshot (`--state <path>`).
    pub state_path: Option<String>,
    /// Optional path to a live `mcp-bridge.json` discovery file (`--bridge <path>`).
    pub bridge_path: Option<String>,
    /// Parsed subcommand.
    pub command: CliCommand,
}

/// Supported `aether` CLI subcommands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    /// `aether tabs list [--workspace <id>]`
    TabsList { workspace_id: Option<String> },
    /// `aether tidy [--workspace <id>] [--apply]`
    Tidy {
        workspace_id: Option<String>,
        apply: bool,
    },
    /// `aether open <url> [--workspace <id>] [--little]`
    Open {
        url: String,
        workspace_id: Option<String>,
        little: bool,
    },
    /// `aether ax-tree <tab_id>`
    AxTree { tab_id: String },
    /// `aether route-test <url> [--workspace <id>] [--opener <tab_id>]`
    RouteTest {
        url: String,
        workspace_id: Option<String>,
        opener_tab_id: Option<String>,
    },
    /// `aether screenshot <tab_id>`
    Screenshot { tab_id: String },
    /// `aether navigate <tab_id> <url>`
    Navigate { tab_id: String, url: String },
    /// `aether click <tab_id> <handle>`
    Click { tab_id: String, handle: String },
    /// `aether type <tab_id> <handle> <text>`
    Type {
        tab_id: String,
        handle: String,
        text: String,
    },
    /// `aether mcp-serve`
    McpServe,
    /// `--help` / `-h`
    Help,
    /// `--version` / `-V`
    Version,
}

/// Errors produced by CLI parsing or execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    /// Invalid or incomplete CLI arguments.
    InvalidArgs(String),
    /// Caller supplied malformed parameters or disallowed URL scheme.
    InvalidInput(String),
    /// Target workspace or tab does not exist.
    NotFound(String),
    /// Blocked by `ExternalAgentPolicy` (`ws-private`, `strict_isolation`, or `ReadOnly`).
    PolicyDenied(String),
    /// Mutation gated on a valid cryptographic HITL [`aether_pilot::checkpoints::CheckpointGrant`].
    CheckpointRequired { tier: RiskTier, reason: String },
    /// Provided [`aether_pilot::checkpoints::CheckpointGrant`] failed verification.
    CheckpointInvalid(CheckpointError),
    /// Bridge rejected bearer token authentication (`-32001`).
    Unauthorized(String),
    /// Bridge or MCP server does not implement the requested method (`-32601`).
    MethodNotFound(String),
    /// I/O or serialization failure.
    Io(String),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgs(msg) => write!(f, "invalid arguments: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::PolicyDenied(msg) => write!(f, "policy denied: {msg}"),
            Self::CheckpointRequired { tier, reason } => {
                write!(f, "checkpoint required ({tier:?}): {reason}")
            }
            Self::CheckpointInvalid(err) => write!(f, "invalid checkpoint grant: {err}"),
            Self::Unauthorized(msg) => write!(f, "unauthorized: {msg}"),
            Self::MethodNotFound(msg) => write!(f, "method not found: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
        }
    }
}

impl std::error::Error for CliError {}

/// Resolves a sibling GUI browser executable (`aether-browser`, falling back to `aether-gpui`)
/// located in the same directory as `current_exe`.
pub fn resolve_sibling_browser_exe(current_exe: &Path) -> Option<PathBuf> {
    let dir = current_exe.parent()?;
    let candidates: &[&str] = if cfg!(windows) {
        &["aether-browser.exe", "aether-gpui.exe"]
    } else {
        &["aether-browser", "aether-gpui"]
    };
    candidates
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// Parses CLI arguments (excluding `argv[0]`).
pub fn parse_cli_args<I, S>(args: I) -> Result<CliInvocation, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
    let mut state_path: Option<String> = None;
    let mut bridge_path: Option<String> = None;
    let mut rest: Vec<String> = Vec::with_capacity(raw.len());
    let mut idx = 0usize;
    while idx < raw.len() {
        let arg = &raw[idx];
        if arg == "--state" {
            let val = raw
                .get(idx + 1)
                .ok_or_else(|| CliError::InvalidArgs("--state requires a file path".to_string()))?;
            state_path = Some(val.clone());
            idx += 2;
            continue;
        }
        if arg == "--bridge" {
            let val = raw.get(idx + 1).ok_or_else(|| {
                CliError::InvalidArgs("--bridge requires a file path".to_string())
            })?;
            bridge_path = Some(val.clone());
            idx += 2;
            continue;
        }
        rest.push(arg.clone());
        idx += 1;
    }

    if rest.is_empty() {
        return Ok(CliInvocation {
            state_path,
            bridge_path,
            command: CliCommand::Help,
        });
    }

    let command = match rest[0].as_str() {
        "-h" | "--help" | "help" => CliCommand::Help,
        "-V" | "--version" | "version" => CliCommand::Version,
        "tabs" => parse_tabs_subcommand(&rest[1..])?,
        "tidy" => parse_tidy_subcommand(&rest[1..])?,
        "open" => parse_open_subcommand(&rest[1..])?,
        "ax-tree" => parse_ax_tree_subcommand(&rest[1..])?,
        "route-test" => parse_route_test_subcommand(&rest[1..])?,
        "screenshot" => {
            if rest.len() != 2 || rest[1].starts_with('-') {
                return Err(CliError::InvalidArgs(
                    "`screenshot` requires exactly <tab_id>".to_string(),
                ));
            }
            CliCommand::Screenshot {
                tab_id: rest[1].clone(),
            }
        }
        "navigate" => {
            if rest.len() != 3 {
                return Err(CliError::InvalidArgs(
                    "`navigate` requires <tab_id> <url>".to_string(),
                ));
            }
            CliCommand::Navigate {
                tab_id: rest[1].clone(),
                url: rest[2].clone(),
            }
        }
        "click" => {
            if rest.len() != 3 {
                return Err(CliError::InvalidArgs(
                    "`click` requires <tab_id> <handle>".to_string(),
                ));
            }
            CliCommand::Click {
                tab_id: rest[1].clone(),
                handle: rest[2].clone(),
            }
        }
        "type" => {
            if rest.len() != 4 {
                return Err(CliError::InvalidArgs(
                    "`type` requires <tab_id> <handle> <text>".to_string(),
                ));
            }
            CliCommand::Type {
                tab_id: rest[1].clone(),
                handle: rest[2].clone(),
                text: rest[3].clone(),
            }
        }
        "mcp-serve" => {
            if rest.len() > 1 {
                return Err(CliError::InvalidArgs(format!(
                    "unexpected argument '{}' for mcp-serve",
                    rest[1]
                )));
            }
            CliCommand::McpServe
        }
        other => {
            return Err(CliError::InvalidArgs(format!(
                "unknown subcommand '{other}'"
            )));
        }
    };

    Ok(CliInvocation {
        state_path,
        bridge_path,
        command,
    })
}

fn parse_tabs_subcommand(args: &[String]) -> Result<CliCommand, CliError> {
    let sub = args
        .first()
        .ok_or_else(|| CliError::InvalidArgs("expected `tabs list`".to_string()))?;
    if sub != "list" {
        return Err(CliError::InvalidArgs(format!(
            "unknown `tabs` subcommand '{sub}'; expected `list`"
        )));
    }
    let mut workspace_id: Option<String> = None;
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--workspace" => {
                let val = args.get(i + 1).ok_or_else(|| {
                    CliError::InvalidArgs("--workspace requires a workspace ID".to_string())
                })?;
                workspace_id = Some(val.clone());
                i += 2;
            }
            other => {
                return Err(CliError::InvalidArgs(format!(
                    "unexpected argument '{other}' for `tabs list`"
                )));
            }
        }
    }
    Ok(CliCommand::TabsList { workspace_id })
}

fn parse_tidy_subcommand(args: &[String]) -> Result<CliCommand, CliError> {
    let mut workspace_id: Option<String> = None;
    let mut apply = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--workspace" => {
                let val = args.get(i + 1).ok_or_else(|| {
                    CliError::InvalidArgs("--workspace requires a workspace ID".to_string())
                })?;
                workspace_id = Some(val.clone());
                i += 2;
            }
            "--apply" => {
                apply = true;
                i += 1;
            }
            other => {
                return Err(CliError::InvalidArgs(format!(
                    "unexpected argument '{other}' for `tidy`"
                )));
            }
        }
    }
    Ok(CliCommand::Tidy {
        workspace_id,
        apply,
    })
}

fn parse_open_subcommand(args: &[String]) -> Result<CliCommand, CliError> {
    let mut url: Option<String> = None;
    let mut workspace_id: Option<String> = None;
    let mut little = false;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--workspace" => {
                let val = args.get(i + 1).ok_or_else(|| {
                    CliError::InvalidArgs("--workspace requires a workspace ID".to_string())
                })?;
                workspace_id = Some(val.clone());
                i += 2;
            }
            "--little" => {
                little = true;
                i += 1;
            }
            flag if flag.starts_with('-') => {
                return Err(CliError::InvalidArgs(format!(
                    "unknown flag '{flag}' for `open`"
                )));
            }
            positional => {
                if url.is_some() {
                    return Err(CliError::InvalidArgs(format!(
                        "unexpected extra positional argument '{positional}' for `open`"
                    )));
                }
                url = Some(positional.to_string());
                i += 1;
            }
        }
    }
    let url = url.ok_or_else(|| CliError::InvalidArgs("`open` requires <url>".to_string()))?;
    Ok(CliCommand::Open {
        url,
        workspace_id,
        little,
    })
}

fn parse_ax_tree_subcommand(args: &[String]) -> Result<CliCommand, CliError> {
    if args.len() != 1 || args[0].starts_with('-') {
        return Err(CliError::InvalidArgs(
            "`ax-tree` requires exactly <tab_id>".to_string(),
        ));
    }
    Ok(CliCommand::AxTree {
        tab_id: args[0].clone(),
    })
}

fn parse_route_test_subcommand(args: &[String]) -> Result<CliCommand, CliError> {
    let mut url: Option<String> = None;
    let mut workspace_id: Option<String> = None;
    let mut opener_tab_id: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--workspace" => {
                let val = args.get(i + 1).ok_or_else(|| {
                    CliError::InvalidArgs("--workspace requires a workspace ID".to_string())
                })?;
                workspace_id = Some(val.clone());
                i += 2;
            }
            "--opener" => {
                let val = args.get(i + 1).ok_or_else(|| {
                    CliError::InvalidArgs("--opener requires a tab ID".to_string())
                })?;
                opener_tab_id = Some(val.clone());
                i += 2;
            }
            flag if flag.starts_with('-') => {
                return Err(CliError::InvalidArgs(format!(
                    "unknown flag '{flag}' for `route-test`"
                )));
            }
            positional => {
                if url.is_some() {
                    return Err(CliError::InvalidArgs(format!(
                        "unexpected extra positional argument '{positional}' for `route-test`"
                    )));
                }
                url = Some(positional.to_string());
                i += 1;
            }
        }
    }
    let url =
        url.ok_or_else(|| CliError::InvalidArgs("`route-test` requires <url>".to_string()))?;
    Ok(CliCommand::RouteTest {
        url,
        workspace_id,
        opener_tab_id,
    })
}

pub(super) fn validate_routable_url(raw_url: &str) -> Result<Url, CliError> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(CliError::InvalidInput("URL cannot be empty".to_string()));
    }
    let parsed =
        Url::parse(trimmed).map_err(|e| CliError::InvalidInput(format!("invalid URL: {e}")))?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed),
        other => Err(CliError::InvalidInput(format!(
            "disallowed URL scheme '{other}'; expected http or https"
        ))),
    }
}

/// CLI usage text printed for `aether --help`.
pub fn cli_help_text() -> &'static str {
    "aether — Aether Browser CLI & policy-gated MCP server\n\n\
     USAGE:\n  \
     aether [--bridge <path> | --state <path>] tabs list [--workspace <id>]\n  \
     aether [--bridge <path> | --state <path>] tidy [--workspace <id>] [--apply]\n  \
     aether [--bridge <path> | --state <path>] open <url> [--workspace <id>] [--little]\n  \
     aether [--bridge <path> | --state <path>] ax-tree <tab_id>\n  \
     aether [--bridge <path> | --state <path>] route-test <url> [--workspace <id>] [--opener <tab_id>]\n  \
     aether [--bridge <path> | --state <path>] screenshot <tab_id>\n  \
     aether [--bridge <path> | --state <path>] navigate <tab_id> <url>\n  \
     aether [--bridge <path> | --state <path>] click <tab_id> <handle>\n  \
     aether [--bridge <path> | --state <path>] type <tab_id> <handle> <text>\n  \
     aether [--bridge <path> | --state <path>] mcp-serve\n"
}
