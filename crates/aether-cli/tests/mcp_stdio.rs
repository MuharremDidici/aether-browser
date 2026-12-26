use aether_cli::{
    CliStateSnapshot, CliTab, JSONRPC_CHECKPOINT_REQUIRED, JSONRPC_POLICY_DENIED,
    MCP_PROTOCOL_VERSION,
};
use aether_core::models::{SpaceRouteBehavior, SpaceRouteMatchType, SpaceRoutingRule, Workspace};
use aether_pilot::perception::{AxRect, RawAxNode};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use uuid::Uuid;

#[test]
fn stdio_mcp_binary_integration_test() {
    let mut state = CliStateSnapshot::default();
    for ws in &mut state.workspaces {
        if ws.id == "ws-work" {
            ws.external_agent_policy = "autonomous-localhost".to_string();
        }
    }
    state.workspaces.push(Workspace {
        id: "ws-strict".into(),
        name: "Strict".into(),
        icon: "lock".into(),
        color: "red".into(),
        partition: "persist:strict".into(),
        is_private: false,
        strict_isolation: true,
        theme_override: None,
        accent_override: None,
        route_mode: "tor".into(),
        locked_by_biometric: false,
        biometric_auto_lock_minutes: 0,
        biometric_lock_on_blur: false,
        external_agent_policy: "autonomous-localhost".into(),
        routing_rules: vec![],
    });
    state.routing_rules.push(SpaceRoutingRule {
        id: "work-github".into(),
        target_workspace_id: "ws-work".into(),
        match_type: SpaceRouteMatchType::Domain,
        pattern: "github.com".into(),
        behavior: SpaceRouteBehavior::SwitchAndOpen,
        enabled: true,
        priority: 20,
        label: None,
    });
    state.tabs.push(CliTab {
        id: "tab-local".into(),
        workspace_id: "ws-work".into(),
        url: "http://127.0.0.1:4173/admin?api_key=leak_me".into(),
        title: "Admin".into(),
        is_private: false,
        little_window: false,
        has_auth_cookies: true,
        dom_snippet: Some("sensitive".into()),
        group_id: None,
    });
    state.ax_trees.insert(
        "tab-local".into(),
        vec![RawAxNode {
            backend_node_id: 7,
            role: "button".into(),
            name: "Deploy".into(),
            value: None,
            href: None,
            form_action: None,
            input_type: None,
            autocomplete: None,
            bounds: AxRect {
                x: 0.0,
                y: 0.0,
                width: 80.0,
                height: 30.0,
            },
            display_none: false,
            visibility_hidden: false,
            opacity: 1.0,
            aria_hidden: false,
            foreground_rgb: None,
            background_rgb: None,
            is_interactive: true,
            children: vec![],
        }],
    );

    let state_file = std::env::temp_dir().join(format!("aether-cli-state-{}.json", Uuid::new_v4()));
    std::fs::write(&state_file, serde_json::to_vec(&state).unwrap()).unwrap();

    let bin = env!("CARGO_BIN_EXE_aether");
    let mut child = Command::new(bin)
        .arg("--state")
        .arg(&state_file)
        .arg("mcp-serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aether mcp-serve");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let mut lines = stdout.lines();

    let mut send = |req: Value| -> Value {
        writeln!(stdin, "{req}").unwrap();
        stdin.flush().unwrap();
        let line = lines.next().expect("response line").unwrap();
        serde_json::from_str(&line).unwrap()
    };

    let init = send(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {}
    }));
    assert_eq!(init["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

    let list = send(json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": {}
    }));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 9);

    let tabs = send(json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "aether_tabs_list", "arguments": {} }
    }));
    assert_eq!(
        tabs["result"]["structuredContent"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let ax = send(json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": { "name": "aether_read_ax_tree", "arguments": { "tab_id": "tab-local" } }
    }));
    assert_eq!(
        ax["result"]["structuredContent"]["nodes"][0]["name"],
        "Deploy"
    );

    let tidy = send(json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": { "name": "aether_tidy_tabs", "arguments": {} }
    }));
    let tidy_str = tidy.to_string();
    assert!(!tidy_str.contains("leak_me"));
    assert!(!tidy_str.contains("sensitive"));

    let route = send(json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": { "name": "aether_space_route_test", "arguments": { "url": "https://github.com/aether" } }
    }));
    assert_eq!(
        route["result"]["structuredContent"]["target_workspace_id"],
        "ws-work"
    );

    let blocked_strict = send(json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": { "name": "aether_tabs_list", "arguments": { "workspace_id": "ws-strict" } }
    }));
    assert_eq!(blocked_strict["error"]["code"], JSONRPC_POLICY_DENIED);

    let gated_tier3 = send(json!({
        "jsonrpc": "2.0",
        "id": 8,
        "method": "tools/call",
        "params": {
            "name": "aether_open_url",
            "arguments": {
                "url": "http://127.0.0.1:4173/pay",
                "workspace_id": "ws-work",
                "action_kind": "PaymentCheckout"
            }
        }
    }));
    assert_eq!(gated_tier3["error"]["code"], JSONRPC_CHECKPOINT_REQUIRED);

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
    let _ = std::fs::remove_file(&state_file);
}
