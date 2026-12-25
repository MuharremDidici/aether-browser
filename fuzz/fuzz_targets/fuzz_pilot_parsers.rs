#![no_main]

//! Fuzz target for `aether-pilot` MCP, AX-Tree, memory, RAG, scheduler, and CSS parsers.

use aether_pilot::{
    compute_action_target_hash, is_loopback_http_url, parse_external_agent_policy,
    sanitize_boost_css, validate_schedule_expr, BoundedScheduler, HybridRagIndex, McpBridgeConfig,
    McpBridgeResponse, MemoryStore, RawAxNode, SanitizeConfig, SanitizedAxTree,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let input = String::from_utf8_lossy(data);

    // MemoryStore::import_json must be atomic on invalid input.
    let mut memory = MemoryStore::new();
    let mem_res = memory.import_json(&input);
    if mem_res.is_err() {
        assert!(
            memory.is_empty(),
            "MemoryStore::import_json must not partially mutate store on error"
        );
    }

    // HybridRagIndex and BoundedScheduler JSON importers must be atomic on error.
    let mut rag = HybridRagIndex::new();
    if rag.import_json(&input).is_err() {
        assert!(
            rag.is_empty(),
            "HybridRagIndex::import_json must not partially mutate store on error"
        );
    }
    let mut scheduler = BoundedScheduler::new();
    if scheduler.import_json(&input).is_err() {
        assert!(
            scheduler.list().is_empty(),
            "BoundedScheduler::import_json must not partially mutate store on error"
        );
    }

    // AX-Tree JSON deserialization and deterministic sanitization.
    if let Ok(roots) = serde_json::from_str::<Vec<RawAxNode>>(&input) {
        let tree = SanitizedAxTree::from_raw(&roots, &SanitizeConfig::default());
        let _ = tree.render_outline();
    }

    // MCP wire structs & policy helpers.
    let _ = serde_json::from_str::<McpBridgeConfig>(&input);
    let _ = serde_json::from_str::<McpBridgeResponse>(&input);
    let _ = parse_external_agent_policy(&input);
    let _ = is_loopback_http_url(&input);
    let _ = compute_action_target_hash(&input);

    // Schedule expression & CSS boost sanitizer parsers.
    let _ = validate_schedule_expr(&input);
    let _ = sanitize_boost_css(&input);
});
