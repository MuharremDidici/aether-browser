#![no_main]

//! Pure in-memory fuzz target for `aether-sync-server` HTTP/1.1 request-head parsing
//! and capability-token derivation (zero sockets, threads, or temporary directories).

use aether_sync_server::{derive_capability_token, parse_http_head_for_fuzz};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Exercise capability token derivation with fuzzed secret/namespace inputs.
    let split = data.len() / 2;
    let ns = String::from_utf8_lossy(&data[split..]);
    let tok = derive_capability_token(&data[..split], &ns);
    assert_eq!(tok.len(), 64, "HMAC-SHA256 hex token must be 64 chars");

    // Exercise the exact HTTP/1.1 head, header, Content-Length, and path-segment parser in memory.
    let capped = &data[..data.len().min(65_536)];
    let _ = parse_http_head_for_fuzz(capped);
});
