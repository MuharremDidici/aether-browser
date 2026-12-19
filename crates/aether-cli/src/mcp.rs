//! JSON-RPC 2.0 protocol types, MCP tool definitions, and stdio server loop.

use crate::{CliError, CliRuntime};
use aether_pilot::checkpoints::{ActionKind, CheckpointGrant};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// Supported MCP protocol version advertised in `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// JSON-RPC 2.0 standard and Aether policy error codes.
pub const JSONRPC_PARSE_ERROR: i64 = -32700;
pub const JSONRPC_INVALID_REQUEST: i64 = -32600;
pub const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
pub const JSONRPC_INVALID_PARAMS: i64 = -32602;
pub const JSONRPC_POLICY_DENIED: i64 = -32003;
pub const JSONRPC_CHECKPOINT_REQUIRED: i64 = -32004;
pub const JSONRPC_NOT_FOUND: i64 = -32005;

/// JSON-RPC 2.0 request envelope.
#[derive(Debug, Clone, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// JSON-RPC 2.0 response envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Value, code: i64, message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
                data,
            }),
        }
    }
}

/// Returns MCP tool descriptors advertised by `tools/list`.
pub fn mcp_tool_definitions() -> Value {
    json!({
        "tools": [
            {
                "name": "aether_tabs_list",
                "description": "List non-private open tabs, optionally filtered by workspace_id. Hard-blocks ws-private and strict_isolation workspaces.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace_id": { "type": "string" }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "aether_open_url",
                "description": "Open an http/https URL in a workspace or via Space Router. Enforces ExternalAgentPolicy and verifies CheckpointGrant for gated or Tier-3 mutations.",
                "inputSchema": {
                    "type": "object",
                    "required": ["url"],
                    "properties": {
                        "url": { "type": "string" },
                        "workspace_id": { "type": "string" },
                        "little": { "type": "boolean" },
                        "action_kind": { "type": "string" },
                        "checkpoint_grant": { "type": "object" }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "aether_read_ax_tree",
                "description": "Read the prompt-injection-sanitized accessibility tree for a tab. Hard-blocks private and strict_isolation workspaces.",
                "inputSchema": {
                    "type": "object",
                    "required": ["tab_id"],
                    "properties": {
                        "tab_id": { "type": "string" }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "aether_tidy_tabs",
                "description": "Build privacy-preserving {tabId, origin, title} tab payloads for tidying; mutating apply=true is gated on policy and CheckpointGrant.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace_id": { "type": "string" },
                        "apply": { "type": "boolean" },
                        "action_kind": { "type": "string" },
                        "checkpoint_grant": { "type": "object" }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "aether_space_route_test",
                "description": "Evaluate Space Router rules and OAuth/SSO loop protection for a URL.",
                "inputSchema": {
                    "type": "object",
                    "required": ["url"],
                    "properties": {
                        "url": { "type": "string" },
                        "workspace_id": { "type": "string" },
                        "opener_tab_id": { "type": "string" }
                    },
                    "additionalProperties": false
                }
            }
        ]
    })
}

/// Dispatches a single raw JSON-RPC 2.0 line. Returns `None` for notifications (no `id`).
pub fn dispatch_jsonrpc_line(runtime: &mut CliRuntime, line: &str) -> Option<JsonRpcResponse> {
    let req: JsonRpcRequest = match serde_json::from_str(line) {
        Ok(r) => r,
        Err(e) => {
            return Some(JsonRpcResponse::err(
                Value::Null,
                JSONRPC_PARSE_ERROR,
                format!("parse error: {e}"),
                None,
            ));
        }
    };

    if req.jsonrpc != "2.0" {
        return Some(JsonRpcResponse::err(
            req.id.unwrap_or(Value::Null),
            JSONRPC_INVALID_REQUEST,
            "jsonrpc must be '2.0'",
            None,
        ));
    }

    let Some(id) = req.id else {
        // JSON-RPC notification (e.g. `notifications/initialized`): no response emitted.
        return None;
    };

    let response = match req.method.as_str() {
        "initialize" => JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "aether-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => JsonRpcResponse::ok(id, mcp_tool_definitions()),
        "tools/call" => dispatch_tools_call(runtime, id, req.params),
        other => JsonRpcResponse::err(
            id,
            JSONRPC_METHOD_NOT_FOUND,
            format!("method '{other}' not found"),
            None,
        ),
    };
    Some(response)
}

#[derive(Debug, Deserialize)]
struct ToolsCallParams {
    name: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Debug, Deserialize)]
struct TabsListArgs {
    #[serde(default)]
    workspace_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenUrlArgs {
    url: String,
    #[serde(default)]
    workspace_id: Option<String>,
    #[serde(default)]
    little: bool,
    #[serde(default)]
    action_kind: Option<ActionKind>,
    #[serde(default)]
    checkpoint_grant: Option<CheckpointGrant>,
}

#[derive(Debug, Deserialize)]
struct ReadAxTreeArgs {
    tab_id: String,
}

#[derive(Debug, Deserialize)]
struct TidyTabsArgs {
    #[serde(default)]
    workspace_id: Option<String>,
    #[serde(default)]
    apply: bool,
    #[serde(default)]
    action_kind: Option<ActionKind>,
    #[serde(default)]
    checkpoint_grant: Option<CheckpointGrant>,
}

#[derive(Debug, Deserialize)]
struct SpaceRouteTestArgs {
    url: String,
    #[serde(default)]
    workspace_id: Option<String>,
    #[serde(default)]
    opener_tab_id: Option<String>,
}

fn dispatch_tools_call(runtime: &mut CliRuntime, id: Value, params: Value) -> JsonRpcResponse {
    let parsed: ToolsCallParams = match serde_json::from_value(params) {
        Ok(p) => p,
        Err(e) => {
            return JsonRpcResponse::err(
                id,
                JSONRPC_INVALID_PARAMS,
                format!("invalid tools/call params: {e}"),
                None,
            );
        }
    };

    let args_val = if parsed.arguments.is_null() {
        json!({})
    } else {
        parsed.arguments
    };

    let outcome: Result<Value, CliError> = match parsed.name.as_str() {
        "aether_tabs_list" => match serde_json::from_value::<TabsListArgs>(args_val) {
            Ok(args) => runtime
                .list_tabs(args.workspace_id.as_deref())
                .and_then(|tabs| {
                    serde_json::to_value(tabs).map_err(|e| CliError::Io(e.to_string()))
                }),
            Err(e) => Err(CliError::InvalidArgs(e.to_string())),
        },
        "aether_open_url" => match serde_json::from_value::<OpenUrlArgs>(args_val) {
            Ok(args) => runtime
                .open_url(
                    &args.url,
                    args.workspace_id.as_deref(),
                    args.little,
                    args.action_kind,
                    args.checkpoint_grant.as_ref(),
                )
                .and_then(|out| serde_json::to_value(out).map_err(|e| CliError::Io(e.to_string()))),
            Err(e) => Err(CliError::InvalidArgs(e.to_string())),
        },
        "aether_read_ax_tree" => match serde_json::from_value::<ReadAxTreeArgs>(args_val) {
            Ok(args) => runtime.read_ax_tree(&args.tab_id).and_then(|tree| {
                serde_json::to_value(tree).map_err(|e| CliError::Io(e.to_string()))
            }),
            Err(e) => Err(CliError::InvalidArgs(e.to_string())),
        },
        "aether_tidy_tabs" => match serde_json::from_value::<TidyTabsArgs>(args_val) {
            Ok(args) => runtime
                .tidy_tabs(
                    args.workspace_id.as_deref(),
                    args.apply,
                    args.action_kind,
                    args.checkpoint_grant.as_ref(),
                )
                .and_then(|out| serde_json::to_value(out).map_err(|e| CliError::Io(e.to_string()))),
            Err(e) => Err(CliError::InvalidArgs(e.to_string())),
        },
        "aether_space_route_test" => match serde_json::from_value::<SpaceRouteTestArgs>(args_val) {
            Ok(args) => runtime
                .space_route_test(
                    &args.url,
                    args.workspace_id.as_deref(),
                    args.opener_tab_id.as_deref(),
                )
                .and_then(|decision| {
                    serde_json::to_value(decision).map_err(|e| CliError::Io(e.to_string()))
                }),
            Err(e) => Err(CliError::InvalidArgs(e.to_string())),
        },
        unknown => {
            return JsonRpcResponse::err(
                id,
                JSONRPC_METHOD_NOT_FOUND,
                format!("unknown MCP tool '{unknown}'"),
                None,
            );
        }
    };

    match outcome {
        Ok(payload) => {
            let text = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
            JsonRpcResponse::ok(
                id,
                json!({
                    "content": [{ "type": "text", "text": text }],
                    "structuredContent": payload,
                    "isError": false
                }),
            )
        }
        Err(err) => cli_error_to_jsonrpc(id, err),
    }
}

fn cli_error_to_jsonrpc(id: Value, err: CliError) -> JsonRpcResponse {
    match err {
        CliError::InvalidArgs(msg) | CliError::InvalidInput(msg) => {
            JsonRpcResponse::err(id, JSONRPC_INVALID_PARAMS, msg, None)
        }
        CliError::NotFound(msg) => JsonRpcResponse::err(id, JSONRPC_NOT_FOUND, msg, None),
        CliError::PolicyDenied(msg) => JsonRpcResponse::err(
            id,
            JSONRPC_POLICY_DENIED,
            msg,
            Some(json!({ "decision": "denied" })),
        ),
        CliError::CheckpointRequired { tier, reason } => JsonRpcResponse::err(
            id,
            JSONRPC_CHECKPOINT_REQUIRED,
            reason,
            Some(json!({ "decision": "requires_checkpoint", "tier": tier })),
        ),
        CliError::CheckpointInvalid(ce) => JsonRpcResponse::err(
            id,
            JSONRPC_POLICY_DENIED,
            ce.to_string(),
            Some(json!({ "decision": "checkpoint_invalid", "error": ce })),
        ),
        CliError::Io(msg) => JsonRpcResponse::err(id, -32603, msg, None),
    }
}

/// Runs the line-delimited JSON-RPC 2.0 MCP server loop over `reader` and `writer`.
pub fn serve_stdio<R: BufRead, W: Write>(
    runtime: &mut CliRuntime,
    reader: R,
    mut writer: W,
) -> Result<(), CliError> {
    for line_res in reader.lines() {
        let line = line_res.map_err(|e| CliError::Io(e.to_string()))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = dispatch_jsonrpc_line(runtime, trimmed) {
            let encoded = serde_json::to_string(&resp).map_err(|e| CliError::Io(e.to_string()))?;
            writeln!(writer, "{encoded}").map_err(|e| CliError::Io(e.to_string()))?;
            writer.flush().map_err(|e| CliError::Io(e.to_string()))?;
        }
    }
    Ok(())
}
