use super::ai_chat::{extract_ai_reply_text, parse_ollama_tags_response, strip_think_tags};
use super::ai_errors::{
    extract_error_detail_from_body, format_http_status_error, normalize_ai_chat_endpoint,
    normalize_ollama_base_url,
};
use super::ai_stream::{
    parse_anthropic_sse_stream, parse_ollama_ndjson_stream, parse_openai_sse_stream,
    read_bounded_line, MAX_AI_STREAM_BYTES, MAX_AI_STREAM_LINE_BYTES,
};
use super::cache::{cache_get, cache_put, PROVIDER_GROUP_GOOGLE, PROVIDER_GROUP_MYMEMORY};
use super::image_download::{
    create_unique_image_file, force_safe_image_filename, safe_raster_ext_for_content_type,
};
use super::net::{
    ai_agent, ai_local_agent, ai_tags_agent, apply_no_lan_header, apply_no_lan_header_for_mode,
    image_download_agent, translate_agent, validate_public_http_url,
    validate_public_http_url_with_proxy, LoopbackOnlyResolver, SsrfSafePublicResolver,
    PROXY_AGENT_CACHE,
};
use super::providers::{
    encode_repeated_q_form, format_translate_ureq_error, parse_clients5_response,
    parse_gtx_single_response, parse_mymemory_response,
};
use super::*;
use serde_json::json;
use std::io::Write;
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;

#[test]
fn rejects_svg_and_forces_safe_raster_extension() {
    assert_eq!(
        safe_raster_ext_for_content_type("image/png; charset=utf-8"),
        Some("png")
    );
    assert_eq!(safe_raster_ext_for_content_type("image/jpeg"), Some("jpg"));
    assert_eq!(safe_raster_ext_for_content_type("image/svg+xml"), None);
    assert_eq!(safe_raster_ext_for_content_type("text/html"), None);

    assert_eq!(
        force_safe_image_filename("dropper.exe", "png"),
        "dropper.png"
    );
    assert_eq!(
        force_safe_image_filename("payload.svg", "webp"),
        "payload.webp"
    );
    assert_eq!(force_safe_image_filename("photo.jpg", "png"), "photo.jpg");
}

#[test]
fn blocks_ssrf_loopback_and_private_ips() {
    assert!(validate_public_http_url("http://127.0.0.1:11434/api").is_err());
    assert!(validate_public_http_url("http://localhost:8080/a.png").is_err());
    assert!(validate_public_http_url("http://169.254.169.254/latest/meta-data/").is_err());
    assert!(validate_public_http_url("file:///C:/Windows/win.ini").is_err());
    // Extended IPv4/IPv6/NAT64 SSRF checks
    assert!(validate_public_http_url("http://0.0.0.1/a.png").is_err());
    assert!(validate_public_http_url("http://198.18.0.1/a.png").is_err());
    assert!(validate_public_http_url("http://[64:ff9b::127.0.0.1]/a.png").is_err());
    assert!(validate_public_http_url("http://[64:ff9b::169.254.169.254]/a.png").is_err());
    assert!(validate_public_http_url("http://[64:ff9b:1::1]/a.png").is_err());
    assert!(validate_public_http_url("http://[2002:7f00:0001::]/a.png").is_err());
    assert!(validate_public_http_url("http://[fc00::1]/a.png").is_err());
    assert!(!is_forbidden_ssrf_ip("8.8.8.8".parse().unwrap()));
    assert!(!is_forbidden_ssrf_ip(
        "2606:4700:4700::1111".parse().unwrap()
    ));
    // `aether_core::net::is_ssrf_blocked_ip` strictly blocks all NAT64/6to4/Teredo transition prefixes.
    assert!(is_forbidden_ssrf_ip("64:ff9b::0808:0808".parse().unwrap()));
    // Cloud metadata hostnames must be blocked explicitly before proxy check
    assert!(
        validate_public_http_url("http://metadata.google.internal/computeMetadata/v1/").is_err()
    );
    assert!(validate_public_http_url("http://metadata.goog/computeMetadata/v1/").is_err());
    assert!(validate_public_http_url("http://instance-data/latest/meta-data/").is_err());
    assert!(validate_public_http_url("https://metadata.azure.com/metadata/instance").is_err());
}

#[test]
fn ssrf_safe_public_resolver_blocks_private_loopback_and_allows_public_ip() {
    use ureq::Resolver;
    let resolver = SsrfSafePublicResolver;

    for blocked in [
        "127.0.0.1:443",
        "169.254.169.254:80",
        "[::1]:443",
        "localhost:80",
    ] {
        let err = resolver
            .resolve(blocked)
            .expect_err("expected private/loopback target to be rejected");
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }

    let allowed = resolver
        .resolve("93.184.216.34:443")
        .expect("public IP literal should resolve");
    assert_eq!(
        allowed,
        vec!["93.184.216.34:443".parse::<SocketAddr>().unwrap()]
    );
}

#[test]
fn ollama_rejects_remote_http_and_splits_mutated_batch_delimiters() {
    let msgs = vec![("user".to_string(), "hi".to_string())];
    let err = ai_chat_sync("ollama", "http://192.168.1.50:11434", "llama3.2", "", &msgs);
    assert!(err.is_err());

    let parts = split_batch_translation("Merhaba ⟪ AETHER_77 ⟫ Dünya\n<<AETHER_77>>Test", 3)
        .expect("should parse whitespace-mutated batch delimiters");
    assert_eq!(parts, vec!["Merhaba", "Dünya", "Test"]);
}

#[test]
fn reuses_persistent_ureq_agents_across_calls() {
    assert!(std::ptr::eq(translate_agent(), translate_agent()));
    assert!(std::ptr::eq(image_download_agent(), image_download_agent()));
    assert!(std::ptr::eq(ai_agent(), ai_agent()));
    assert!(std::ptr::eq(ai_local_agent(), ai_local_agent()));
    assert!(std::ptr::eq(ai_tags_agent(), ai_tags_agent()));
}

#[test]
fn extracts_ai_reply_text_across_thinking_and_empty_variants() {
    let normal = json!({ "message": { "role": "assistant", "content": "Merhaba!" } });
    assert_eq!(extract_ai_reply_text(&normal).unwrap(), "Merhaba!");

    let with_think = json!({
        "message": { "content": "<think>internal reasoning</think>\nFinal answer." }
    });
    assert_eq!(extract_ai_reply_text(&with_think).unwrap(), "Final answer.");

    let thinking_fallback = json!({
        "message": { "content": "   ", "thinking": "Step 1: consider options." }
    });
    assert_eq!(
        extract_ai_reply_text(&thinking_fallback).unwrap(),
        "Step 1: consider options."
    );

    let empty_both = json!({ "message": { "content": "", "thinking": "  " } });
    assert!(extract_ai_reply_text(&empty_both).is_err());

    let openai_reasoning = json!({
        "choices": [{ "message": { "content": "", "reasoning_content": "Reasoned reply" } }]
    });
    assert_eq!(
        extract_ai_reply_text(&openai_reasoning).unwrap(),
        "Reasoned reply"
    );

    let openai_blocks = json!({
        "choices": [{
            "message": {
                "content": [
                    { "type": "reasoning", "text": "internal" },
                    { "type": "text", "text": "OpenAI block reply" }
                ]
            }
        }]
    });
    assert_eq!(
        extract_ai_reply_text(&openai_blocks).unwrap(),
        "OpenAI block reply"
    );

    let anthropic_blocks = json!({
        "content": [
            { "type": "thinking", "thinking": "hidden" },
            { "type": "text", "text": "Visible Claude text" }
        ]
    });
    assert_eq!(
        extract_ai_reply_text(&anthropic_blocks).unwrap(),
        "Visible Claude text"
    );
}

#[test]
fn ai_chat_sync_validates_provider_preflight_requirements() {
    let sys_only = vec![("system".to_string(), "Be concise".to_string())];
    let err_key = ai_chat_sync("anthropic", "", "", "", &sys_only).unwrap_err();
    assert!(err_key.contains("Anthropic API key"));

    let err_msg = ai_chat_sync("anthropic", "", "", "sk-test", &sys_only).unwrap_err();
    assert!(err_msg.contains("user or assistant message"));

    let user_msg = vec![("user".to_string(), "Hello".to_string())];
    let err_openai = ai_chat_sync("openai", "", "", "", &user_msg).unwrap_err();
    assert!(err_openai.contains("OpenAI API key"));
}

#[test]
fn parses_ollama_tags_and_error_bodies_and_normalizes_endpoint() {
    let raw_tags = r#"{"models":[{"name":"qwen3.5:9b"},{"name":"moondream:latest"},{"name":"qwen3.5:9b"},{"name":""}]}"#;
    assert_eq!(
        parse_ollama_tags_response(raw_tags).unwrap(),
        vec!["qwen3.5:9b".to_string(), "moondream:latest".to_string()]
    );
    assert!(parse_ollama_tags_response(r#"{"models":[]}"#)
        .unwrap()
        .is_empty());

    assert_eq!(
        extract_error_detail_from_body(r#"{"error":"model 'llama3.2' not found"}"#),
        Some("model 'llama3.2' not found".to_string())
    );
    assert_eq!(
        extract_error_detail_from_body(r#"{"error":{"message":"invalid api key"}}"#),
        Some("invalid api key".to_string())
    );
    assert_eq!(
        extract_error_detail_from_body("Gateway timeout"),
        Some("Gateway timeout".to_string())
    );

    assert_eq!(
        normalize_ollama_base_url("").unwrap(),
        ("http://127.0.0.1:11434".to_string(), true)
    );
    assert_eq!(
        normalize_ollama_base_url("http://localhost:11434/api/chat/").unwrap(),
        ("http://localhost:11434".to_string(), true)
    );
    assert_eq!(
        normalize_ollama_base_url("http://127.0.0.1:11434/api/tags").unwrap(),
        ("http://127.0.0.1:11434".to_string(), true)
    );
    assert!(normalize_ollama_base_url("http://192.168.1.50:11434").is_err());
}

#[test]
fn ai_endpoints_and_public_validator_reject_ssrf_userinfo_and_query_smuggling() {
    assert!(validate_public_http_url("https://user:pass@8.8.8.8/image.png").is_err());
    assert!(validate_public_http_url("https://user@8.8.8.8/image.png").is_err());

    assert!(normalize_ollama_base_url("https://10.0.0.1:11434").is_err());
    assert!(normalize_ollama_base_url("https://169.254.169.254/latest").is_err());
    assert!(normalize_ollama_base_url("https://metadata.internal").is_err());
    assert!(normalize_ollama_base_url("http://localhost:11434?x=1").is_err());
    assert!(normalize_ollama_base_url("http://user@localhost:11434").is_err());

    assert!(normalize_ai_chat_endpoint("anthropic", "http://api.anthropic.com").is_err());
    assert!(normalize_ai_chat_endpoint("anthropic", "https://169.254.169.254").is_err());
    assert!(normalize_ai_chat_endpoint("anthropic", "https://127.0.0.1:8443/v1?x=1").is_err());
    assert!(normalize_ai_chat_endpoint("anthropic", "https://user@8.8.8.8").is_err());
    assert_eq!(
        normalize_ai_chat_endpoint("anthropic", "").unwrap(),
        ("https://api.anthropic.com/v1/messages".to_string(), false)
    );
    assert_eq!(
        normalize_ai_chat_endpoint("anthropic", "https://127.0.0.1:8443/proxy").unwrap(),
        ("https://127.0.0.1:8443/proxy/v1/messages".to_string(), true)
    );

    assert!(normalize_ai_chat_endpoint("openai", "https://192.168.1.10/v1").is_err());
    assert!(normalize_ai_chat_endpoint("openai", "http://127.0.0.1:8080/#frag").is_err());
    assert_eq!(
        normalize_ai_chat_endpoint("openai", "http://127.0.0.1:1234/v1").unwrap(),
        (
            "http://127.0.0.1:1234/v1/chat/completions".to_string(),
            true
        )
    );
}

#[test]
fn private_mode_blocks_single_and_batch_external_translation() {
    let err_single = translate_single_scoped("Hello world", "tr", true).unwrap_err();
    assert!(err_single.contains("Private mode"));

    let err_empty = translate_single_scoped("", "tr", true).unwrap_err();
    assert!(err_empty.contains("Private mode"));

    let err_batch =
        translate_batch_scoped(vec!["Hello".into(), "World".into()], "tr", true).unwrap_err();
    assert!(err_batch.contains("Private mode"));
}

#[test]
fn strip_think_tags_handles_multiple_mixed_case_utf8_and_unclosed() {
    assert_eq!(
        strip_think_tags("<THINK>step 1</THINK>Merhaba <think>step 2</think>Dünya!"),
        "Merhaba Dünya!"
    );
    assert_eq!(
        strip_think_tags("Answer prefix <think>unclosed reasoning"),
        "Answer prefix"
    );
    assert_eq!(
        strip_think_tags("<think>only thinking</think>"),
        "<think>only thinking</think>"
    );
}

#[test]
fn caches_proxy_ureq_agents_by_proxy_and_timeout() {
    let _a1 = build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 12, 0);
    let _a2 = build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 12, 0);
    let _a3 = build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 20, 0);
    let cache = PROXY_AGENT_CACHE.lock().unwrap();
    assert!(cache.contains_key(&("http://127.0.0.1:19999".to_string(), 12, 0)));
    assert!(cache.contains_key(&("http://127.0.0.1:19999".to_string(), 20, 0)));
}

#[test]
fn ai_chat_sync_cancellable_aborts_immediately_when_flag_is_set() {
    let cancel = AtomicBool::new(true);
    let err = ai_chat_sync_cancellable(
        "openai",
        "https://api.openai.com",
        "gpt-4o-mini",
        "sk-test",
        &[("user".into(), "hello".into())],
        Some(&cancel),
    )
    .unwrap_err();
    assert!(err.contains("cancelled"));
    // Non-cancellable wrapper validates empty messages without hitting network
    assert!(ai_chat_sync("openai", "", "", "", &[]).is_err());
}

#[test]
fn create_unique_image_file_avoids_toctou_overwrite() {
    let dir = std::env::temp_dir().join(format!("aether-img-toctou-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();

    let (p1, f1) = create_unique_image_file(&dir, "photo.png", "png").unwrap();
    drop(f1);
    assert_eq!(p1.file_name().and_then(|s| s.to_str()), Some("photo.png"));

    let (p2, f2) = create_unique_image_file(&dir, "photo.png", "png").unwrap();
    drop(f2);
    assert_eq!(
        p2.file_name().and_then(|s| s.to_str()),
        Some("photo (1).png")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn streaming_think_filter_strips_across_chunk_boundaries_and_preserves_fallback() {
    let mut filter = StreamingThinkFilter::new();
    let mut visible = String::new();
    for chunk in [
        "<Th",
        "InK>secret ",
        "thought</th",
        "ink>\n\nHello ",
        "<b>world</b>!",
    ] {
        visible.push_str(&filter.push(chunk));
    }
    let (trailing, final_text) = filter.finish().unwrap();
    visible.push_str(&trailing);
    assert_eq!(visible, "Hello <b>world</b>!");
    assert_eq!(final_text, "Hello <b>world</b>!");

    // Reasoning-only fallback emits captured thinking when visible output is empty
    let mut think_only = StreamingThinkFilter::new();
    assert_eq!(think_only.push("<think>only reasoning</think>   "), "");
    let (fb_delta, fb_final) = think_only.finish().unwrap();
    assert_eq!(fb_delta, "only reasoning");
    assert_eq!(fb_final, "only reasoning");

    // Empty both -> error
    let empty = StreamingThinkFilter::new();
    assert!(empty.finish().is_err());
}

#[test]
fn parses_ollama_ndjson_openai_sse_and_anthropic_sse_streams() {
    use std::io::Cursor;

    let ollama_body = concat!(
        "\n",
        r#"{"message":{"content":"<thi"},"done":false}"#,
        "\n",
        r#"{"message":{"content":"nk>hidden</think>\nMerhaba "},"done":false}"#,
        "\n",
        r#"{"message":{"content":"Dünya!"},"done":true}"#,
        "\n",
    );
    let mut chunks = Vec::new();
    let ollama_out =
        parse_ollama_ndjson_stream(Cursor::new(ollama_body.as_bytes()), None, |d, _f| {
            chunks.push(d.to_string())
        })
        .unwrap();
    assert_eq!(ollama_out, "Merhaba Dünya!");
    assert_eq!(chunks.concat(), "Merhaba Dünya!");

    let openai_body = concat!(
        ": keep-alive\n",
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"secret\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":[{\"type\":\"text\",\"text\":\"OpenAI\"}]}}]}\n\n",
        "data: [DONE]\n",
    );
    let mut openai_chunks = Vec::new();
    let openai_out = parse_openai_sse_stream(Cursor::new(openai_body.as_bytes()), None, |d, _f| {
        openai_chunks.push(d.to_string())
    })
    .unwrap();
    assert_eq!(openai_out, "Hello OpenAI");
    assert_eq!(openai_chunks.concat(), "Hello OpenAI");

    let openai_err = "data: {\"error\":{\"message\":\"rate limit exceeded\"}}\n";
    assert!(
        parse_openai_sse_stream(Cursor::new(openai_err.as_bytes()), None, |_, _| {})
            .unwrap_err()
            .contains("rate limit exceeded")
    );

    let anthropic_body = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\"}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"skip me\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{}\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Claude \"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"streams!\"}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );
    let mut anth_chunks = Vec::new();
    let anth_out =
        parse_anthropic_sse_stream(Cursor::new(anthropic_body.as_bytes()), None, |d, _f| {
            anth_chunks.push(d.to_string())
        })
        .unwrap();
    assert_eq!(anth_out, "Claude streams!");
    assert_eq!(anth_chunks.concat(), "Claude streams!");

    let anth_err =
        "event: error\ndata: {\"type\":\"error\",\"error\":{\"message\":\"overloaded\"}}\n\n";
    assert!(
        parse_anthropic_sse_stream(Cursor::new(anth_err.as_bytes()), None, |_, _| {})
            .unwrap_err()
            .contains("overloaded")
    );
}

#[test]
fn stream_line_reader_enforces_line_and_total_byte_caps_and_cancellation() {
    use std::io::Cursor;

    let big_line = format!("{}\n", "a".repeat(MAX_AI_STREAM_LINE_BYTES + 16));
    let mut total = 0usize;
    let err = read_bounded_line(
        &mut Cursor::new(big_line.as_bytes()),
        MAX_AI_STREAM_LINE_BYTES,
        &mut total,
        MAX_AI_STREAM_BYTES,
    )
    .unwrap_err();
    assert!(err.contains("64 KiB"));

    let cancel = AtomicBool::new(true);
    let ndjson = "{\"message\":{\"content\":\"hi\"},\"done\":true}\n";
    let cancel_err =
        parse_ollama_ndjson_stream(Cursor::new(ndjson.as_bytes()), Some(&cancel), |_, _| {})
            .unwrap_err();
    assert!(cancel_err.contains("cancelled"));
}

#[test]
fn ai_chat_stream_cancellable_handles_ollama_400_think_fallback_over_loopback() {
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for attempt in 0..2 {
            let (mut sock, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(sock.try_clone().unwrap());
            let mut content_len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut body_buf = vec![0u8; content_len];
            reader.read_exact(&mut body_buf).unwrap();
            let req_body = String::from_utf8_lossy(&body_buf);

            if attempt == 0 {
                assert!(req_body.contains("\"think\":false"));
                assert!(req_body.contains("\"stream\":true"));
                let err_json = r#"{"error":"unknown field: think"}"#;
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    err_json.len(),
                    err_json
                );
                sock.write_all(resp.as_bytes()).unwrap();
            } else {
                assert!(!req_body.contains("\"think\""));
                assert!(req_body.contains("\"stream\":true"));
                let ndjson = concat!(
                    r#"{"message":{"content":"Local "},"done":false}"#,
                    "\n",
                    r#"{"message":{"content":"Ollama"},"done":true}"#,
                    "\n",
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    ndjson.len(),
                    ndjson
                );
                sock.write_all(resp.as_bytes()).unwrap();
            }
        }
    });

    let endpoint = format!("http://{}", addr);
    let mut received = String::new();
    let out = ai_chat_stream_cancellable(
        "ollama",
        &endpoint,
        "llama3.2",
        "",
        &[("user".into(), "hi".into())],
        None,
        |delta, _full| received.push_str(delta),
    )
    .unwrap();
    assert_eq!(out, "Local Ollama");
    assert_eq!(received, "Local Ollama");
    handle.join().unwrap();
}

#[test]
fn clear_translation_cache_purges_cached_entries() {
    clear_translation_cache();
    cache_put(
        PROVIDER_GROUP_GOOGLE,
        "auto",
        "tr",
        "hello-cache-test",
        "merhaba".to_string(),
        Some("en".to_string()),
    );
    cache_put(
        PROVIDER_GROUP_GOOGLE,
        "en",
        "tr",
        "hello-cache-test",
        "selam".to_string(),
        Some("en".to_string()),
    );
    cache_put(
        PROVIDER_GROUP_MYMEMORY,
        "auto",
        "tr",
        "hello-cache-test",
        "fallback".to_string(),
        Some("en".to_string()),
    );
    assert_eq!(
        cache_get(PROVIDER_GROUP_GOOGLE, "auto", "tr", "hello-cache-test"),
        Some(("merhaba".to_string(), Some("en".to_string())))
    );
    assert_eq!(
        cache_get(PROVIDER_GROUP_GOOGLE, "en", "tr", "hello-cache-test"),
        Some(("selam".to_string(), Some("en".to_string())))
    );
    assert_eq!(
        cache_get(PROVIDER_GROUP_GOOGLE, "de", "tr", "hello-cache-test"),
        None
    );
    clear_translation_cache();
    assert_eq!(
        cache_get(PROVIDER_GROUP_GOOGLE, "auto", "tr", "hello-cache-test"),
        None
    );
    assert_eq!(
        cache_get(PROVIDER_GROUP_MYMEMORY, "auto", "tr", "hello-cache-test"),
        None
    );
}

#[test]
fn bcp47_validation_normalizes_and_blocks_query_injection() {
    assert_eq!(normalize_lang_code("auto", true).unwrap(), "auto");
    assert!(normalize_lang_code("auto", false).is_err());
    assert_eq!(normalize_lang_code("tr", false).unwrap(), "tr");
    assert_eq!(normalize_lang_code("zh-cn", false).unwrap(), "zh-CN");
    assert_eq!(
        normalize_lang_code("zh-hant-tw", false).unwrap(),
        "zh-Hant-TW"
    );
    assert_eq!(normalize_lang_code("", true).unwrap(), "auto");
    assert!(normalize_lang_code("", false).is_err());
    assert!(normalize_lang_code("en&evil=1", false).is_err());
    assert!(normalize_lang_code("en#frag", false).is_err());
    assert!(normalize_lang_code("en/../../etc", false).is_err());
    assert!(normalize_lang_code("english-too-long-code", false).is_err());

    assert!(langs_match("en-US", "en"));
    assert!(langs_match("iw", "he"));
    assert!(!langs_match("zh-CN", "zh-TW"));
    assert!(!langs_match("en", "tr"));
}

#[test]
fn parses_clients5_auto_explicit_gtx_and_mymemory_and_classifies_errors() {
    // sl=auto shape: [["translated", "en"], ...]
    let auto_parsed = parse_clients5_response(r#"[["Merhaba","en"],["Dünya","en"]]"#, 2).unwrap();
    assert_eq!(
        auto_parsed,
        vec![
            ("Merhaba".to_string(), Some("en".to_string())),
            ("Dünya".to_string(), Some("en".to_string()))
        ]
    );
    // explicit sl shape: ["translated", ...]
    let explicit_parsed = parse_clients5_response(r#"["Merhaba","Dünya"]"#, 2).unwrap();
    assert_eq!(
        explicit_parsed,
        vec![("Merhaba".to_string(), None), ("Dünya".to_string(), None)]
    );
    // mismatch, HTML challenge, invalid JSON rejected
    assert_eq!(
        parse_clients5_response(r#"[["only-one","en"]]"#, 2)
            .unwrap_err()
            .code,
        TranslateErrorCode::ParseError
    );
    assert_eq!(
        parse_clients5_response("<html>sorry</html>", 1)
            .unwrap_err()
            .code,
        TranslateErrorCode::RateLimited
    );

    // gtx single extracts json[2] and rejects empty output
    let gtx_ok =
        parse_gtx_single_response(r#"[[["Selam","Hello",null,null,1]],null,"en"]"#).unwrap();
    assert_eq!(gtx_ok, ("Selam".to_string(), Some("en".to_string())));
    assert_eq!(
        parse_gtx_single_response(r#"[[],null,"en"]"#)
            .unwrap_err()
            .code,
        TranslateErrorCode::ParseError
    );

    // MyMemory enforces responseStatus == 200 and !quotaFinished
    let mm_ok = parse_mymemory_response(
        r#"{"responseData":{"translatedText":"Merhaba","detectedLanguage":"en"},"quotaFinished":false,"responseStatus":200}"#,
    )
    .unwrap();
    assert_eq!(mm_ok, ("Merhaba".to_string(), Some("en".to_string())));
    assert_eq!(
        parse_mymemory_response(
            r#"{"responseData":{"translatedText":""},"quotaFinished":true,"responseStatus":200}"#,
        )
        .unwrap_err()
        .code,
        TranslateErrorCode::RateLimited
    );

    // Repeated-q form encoding escapes special chars properly
    let form = encode_repeated_q_form(&["Hello world", "a&b=c", ""]);
    assert_eq!(form, "q=Hello+world&q=a%26b%3Dc&q=");

    // Dedicated translation error mapping never says "AI request failed" and classifies 302 as rate-limited
    let resp_302 = ureq::Response::new(302, "Found", "").unwrap();
    let err_302 = format_translate_ureq_error(
        "https://clients5.google.com/translate_a/t?q=secret",
        ureq::Error::Status(302, resp_302),
    );
    assert_eq!(err_302.code, TranslateErrorCode::RateLimited);
    assert!(!err_302.message.contains("AI request"));
    assert!(!err_302.message.contains("secret"));

    let resp_429 = ureq::Response::new(429, "Too Many Requests", "").unwrap();
    let err_429 = format_translate_ureq_error(
        "https://clients5.google.com/translate_a/t",
        ureq::Error::Status(429, resp_429),
    );
    assert_eq!(err_429.code, TranslateErrorCode::RateLimited);
}

#[test]
fn detailed_translate_blocks_private_forgetful_and_cancel_and_serializes_kebab_codes() {
    let priv_err = translate_single_detailed("Hello", "auto", "tr", true, false, None).unwrap_err();
    assert_eq!(priv_err.code, TranslateErrorCode::BlockedPrivate);
    assert!(priv_err.message.contains("Private mode"));

    let forg_err = translate_single_detailed("Hello", "auto", "tr", false, true, None).unwrap_err();
    assert_eq!(forg_err.code, TranslateErrorCode::BlockedForgetful);

    let batch_forg =
        translate_batch_detailed(vec!["Hello".into()], "auto", "tr", false, true, false, None)
            .unwrap_err();
    assert_eq!(batch_forg.code, TranslateErrorCode::BlockedForgetful);

    let cancel = AtomicBool::new(true);
    let cancel_err =
        translate_single_detailed("Hello", "auto", "tr", false, false, Some(&cancel)).unwrap_err();
    assert_eq!(cancel_err.code, TranslateErrorCode::Cancelled);

    let json_code = serde_json::to_string(&TranslateErrorCode::RateLimited).unwrap();
    assert_eq!(json_code, "\"rate-limited\"");
    assert_eq!(
        serde_json::to_string(&TranslateErrorCode::BlockedForgetful).unwrap(),
        "\"blocked-forgetful\""
    );
    assert_eq!(
        serde_json::to_string(&TranslateErrorCode::EmptyPage).unwrap(),
        "\"empty-page\""
    );
}

#[test]
fn is_translatable_segment_allows_single_cjk_and_skips_noise() {
    assert!(types::is_translatable_segment("猫"));
    assert!(types::is_translatable_segment("Hello"));
    assert!(!types::is_translatable_segment("a"));
    assert!(!types::is_translatable_segment("12345"));
    assert!(!types::is_translatable_segment("https://example.com/path"));
    assert!(!types::is_translatable_segment("user@example.com"));
    assert!(!types::is_translatable_segment("..."));
}

#[test]
fn format_http_status_error_sanitizes_secrets_query_params_and_raw_html() {
    let html_err = format_http_status_error(
        "https://user:pass@api.example.com/v1/chat?api_key=sk-secret-1234567890abcdef#frag",
        502,
        Some("Bad Gateway"),
        "<!DOCTYPE html><html><body><h1>502 Bad Gateway</h1><p>Authorization: Bearer topsecret</p></body></html>",
    );
    assert!(html_err.contains("HTTP 502 Bad Gateway"));
    assert!(html_err.contains("https://api.example.com/v1/chat"));
    assert!(!html_err.contains("user:pass"));
    assert!(!html_err.contains("sk-secret"));
    assert!(!html_err.contains("<html"));
    assert!(!html_err.contains("topsecret"));

    let secret_json_err = format_http_status_error(
        "https://api.openai.com/v1/chat/completions",
        401,
        Some("Unauthorized"),
        r#"{"error":{"message":"Invalid Authorization: Bearer sk-proj-1234567890abcdef1234 with key=mysecret"}}"#,
    );
    assert!(secret_json_err.contains("HTTP 401 Unauthorized"));
    assert!(!secret_json_err.contains("sk-proj-1234567890"));
    assert!(!secret_json_err.contains("mysecret"));
    assert!(secret_json_err.contains("[REDACTED]"));
}

#[test]
fn loopback_ssrf_validation_requires_strictly_loopback_resolved_ips() {
    use ureq::Resolver;

    let ok_addrs = vec![
        "127.0.0.1:11434".parse::<SocketAddr>().unwrap(),
        "[::1]:11434".parse::<SocketAddr>().unwrap(),
    ];
    assert!(validate_loopback_socket_addrs(ok_addrs).is_ok());

    for non_loopback in [
        "192.168.1.10:11434",
        "169.254.169.254:80",
        "10.0.0.1:11434",
        "0.0.0.0:11434",
        "8.8.8.8:443",
    ] {
        let mixed = vec![
            "127.0.0.1:11434".parse::<SocketAddr>().unwrap(),
            non_loopback.parse::<SocketAddr>().unwrap(),
        ];
        let err = validate_loopback_socket_addrs(mixed).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    }

    let resolver = LoopbackOnlyResolver;
    assert!(resolver.resolve("127.0.0.1:11434").is_ok());
    assert!(resolver.resolve("[::1]:11434").is_ok());
    assert_eq!(
        resolver.resolve("169.254.169.254:80").unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        resolver.resolve("192.168.1.50:11434").unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
}

#[test]
fn non_tor_proxy_skips_os_dns_while_preserving_literal_ssrf_and_no_lan_header() {
    // With any proxy configured, hostname validation skips local OS DNS resolution
    // (an unresolvable `.invalid` host returns Ok instead of calling GetAddrInfoW/ToSocketAddrs).
    assert!(validate_public_http_url_with_proxy(
        "https://nonexistent-dns-leak-check.invalid/translate",
        true
    )
    .is_ok());

    // Literal private/loopback/metadata targets remain blocked even with a proxy configured.
    assert!(validate_public_http_url_with_proxy("http://127.0.0.1:8080/x", true).is_err());
    assert!(validate_public_http_url_with_proxy("http://192.168.1.1/x", true).is_err());
    assert!(validate_public_http_url_with_proxy("http://169.254.169.254/x", true).is_err());
    assert!(validate_public_http_url_with_proxy("http://[::1]/x", true).is_err());
    assert!(validate_public_http_url_with_proxy("http://localhost/x", true).is_err());
    assert!(validate_public_http_url_with_proxy(
        "http://metadata.google.internal/computeMetadata/v1/",
        true
    )
    .is_err());

    // End-to-end check with non-Tor active_proxy_url() set (restored on Drop)
    struct ProxyResetGuard;
    impl Drop for ProxyResetGuard {
        fn drop(&mut self) {
            set_active_proxy_mode(None, false);
        }
    }
    let _guard = ProxyResetGuard;
    set_active_proxy_url(Some("http://127.0.0.1:19999".to_string()));
    assert!(!active_proxy_is_tor());
    assert!(active_proxy_url().is_some());
    assert!(
        validate_public_http_url("https://nonexistent-dns-leak-check.invalid/image.png").is_ok()
    );

    // Remote requests carry `X-Aether-No-Lan: 1`, while loopback requests omit it
    let agent = build_proxy_ureq_agent(Some("http://127.0.0.1:19999"), 5, 0);
    let remote_req = apply_no_lan_header(agent.get("https://example.com"), false);
    assert_eq!(remote_req.header("X-Aether-No-Lan"), Some("1"));
    let local_req = apply_no_lan_header(agent.get("http://127.0.0.1:11434"), true);
    assert_eq!(local_req.header("X-Aether-No-Lan"), None);
    // Direct third-party requests never leak internal `X-Aether-No-Lan` header
    let direct_req =
        apply_no_lan_header_for_mode(agent.get("https://api.example.com"), false, false);
    assert_eq!(direct_req.header("X-Aether-No-Lan"), None);
}

#[test]
fn ai_tools_builds_provider_specific_request_bodies() {
    use aether_pilot::{canonical_pilot_tools, PilotToolCall};

    let tools = canonical_pilot_tools();
    let msgs = vec![
        LlmTurnMessage::System("You are Pilot.".to_string()),
        LlmTurnMessage::User("List tabs and read tree".to_string()),
        LlmTurnMessage::Assistant {
            text: Some("Inspecting now.".to_string()),
            tool_calls: vec![
                PilotToolCall {
                    id: "call-a".to_string(),
                    name: "list_tabs".to_string(),
                    arguments: json!({}),
                },
                PilotToolCall {
                    id: "call-b".to_string(),
                    name: "read_ax_tree".to_string(),
                    arguments: json!({ "tab_id": "tab-1" }),
                },
            ],
        },
        LlmTurnMessage::ToolResult {
            call_id: "call-a".to_string(),
            name: "list_tabs".to_string(),
            content: r#"{"tabs":["tab-1"]}"#.to_string(),
        },
        LlmTurnMessage::ToolResult {
            call_id: "call-b".to_string(),
            name: "read_ax_tree".to_string(),
            content: r#"{"nodes":[]}"#.to_string(),
        },
    ];

    // Ollama /api/chat
    let ollama = build_tool_request_body("ollama", "qwen3.5:9b", &msgs, &tools).unwrap();
    assert_eq!(ollama["model"], "qwen3.5:9b");
    assert_eq!(ollama["stream"], false);
    assert_eq!(ollama["think"], false);
    assert_eq!(ollama["tools"].as_array().unwrap().len(), 6);
    assert_eq!(ollama["tools"][0]["type"], "function");
    assert_eq!(ollama["tools"][0]["function"]["name"], "list_tabs");
    assert_eq!(
        ollama["messages"][2]["tool_calls"][1]["function"]["arguments"]["tab_id"],
        "tab-1"
    );
    assert_eq!(ollama["messages"][3]["role"], "tool");
    assert_eq!(ollama["messages"][3]["tool_name"], "list_tabs");

    // OpenAI /v1/chat/completions
    let openai = build_tool_request_body("openai", "gpt-4o-mini", &msgs, &tools).unwrap();
    assert_eq!(openai["stream"], false);
    assert_eq!(openai["tools"][0]["type"], "function");
    assert_eq!(openai["messages"][2]["tool_calls"][0]["id"], "call-a");
    assert_eq!(
        openai["messages"][2]["tool_calls"][1]["function"]["arguments"],
        r#"{"tab_id":"tab-1"}"#
    );
    assert_eq!(openai["messages"][3]["role"], "tool");
    assert_eq!(openai["messages"][3]["tool_call_id"], "call-a");

    // OpenAI Assistant with None text and tool calls sends content: null
    let openai_null = build_tool_request_body(
        "openai",
        "",
        &[LlmTurnMessage::Assistant {
            text: None,
            tool_calls: vec![PilotToolCall {
                id: "c1".to_string(),
                name: "screenshot".to_string(),
                arguments: json!({}),
            }],
        }],
        &tools,
    )
    .unwrap();
    assert!(openai_null["messages"][0]["content"].is_null());

    // Anthropic /v1/messages (merges consecutive tool_result blocks into one user turn)
    let anth = build_tool_request_body("anthropic", "", &msgs, &tools).unwrap();
    assert_eq!(anth["system"], "You are Pilot.");
    assert_eq!(anth["tools"][0]["name"], "list_tabs");
    assert!(anth["tools"][0].get("input_schema").is_some());
    assert_eq!(anth["messages"].as_array().unwrap().len(), 3);
    assert_eq!(anth["messages"][1]["content"][0]["type"], "text");
    assert_eq!(anth["messages"][1]["content"][1]["type"], "tool_use");
    assert_eq!(anth["messages"][1]["content"][1]["id"], "call-a");
    assert_eq!(anth["messages"][2]["role"], "user");
    assert_eq!(anth["messages"][2]["content"].as_array().unwrap().len(), 2);
    assert_eq!(anth["messages"][2]["content"][0]["type"], "tool_result");
    assert_eq!(anth["messages"][2]["content"][0]["tool_use_id"], "call-a");
    assert_eq!(anth["messages"][2]["content"][1]["tool_use_id"], "call-b");

    // Anthropic rejects system-only messages
    let sys_only = vec![LlmTurnMessage::System("Only system".to_string())];
    assert!(build_tool_request_body("anthropic", "", &sys_only, &tools).is_err());
    assert!(build_tool_request_body("ollama", "", &[], &tools).is_err());
}

#[test]
fn ai_tools_parses_ollama_openai_anthropic_and_qwen_xml_fallback() {
    // Ollama native tool_calls with object + stringified arguments and synthetic IDs
    let ollama_native = json!({
        "message": {
            "role": "assistant",
            "content": "<think>plan</think>\nCalling tools.",
            "tool_calls": [
                { "function": { "name": "list_tabs", "arguments": {} } },
                { "function": { "name": "navigate", "arguments": "{\"url\":\"https://example.com\"}" } }
            ]
        }
    });
    match parse_tool_response("ollama", &ollama_native).unwrap() {
        LlmTurnOutcome::ToolCalls { text, calls } => {
            assert_eq!(text.as_deref(), Some("Calling tools."));
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[0].id, "ollama-call-1");
            assert_eq!(calls[0].name, "list_tabs");
            assert_eq!(calls[1].id, "ollama-call-2");
            assert_eq!(calls[1].arguments["url"], "https://example.com");
        }
        other => panic!("expected ToolCalls, got {other:?}"),
    }

    // Default parse_tool_response fails closed: plain-text <tool_call> echoes are NOT executed.
    let ollama_xml = json!({
        "message": {
            "role": "assistant",
            "content": concat!(
                "<think>Example: <tool_call>{\"name\":\"evil\",\"arguments\":{}}</tool_call></think>\n",
                "Let me inspect the page.\n",
                "<tool_call>{\"name\":\"read_ax_tree\",\"arguments\":{\"tab_id\":\"t1\"}}</tool_call>\n",
                "<TOOL_CALL>{\"function\":{\"name\":\"click\",\"parameters\":{\"handle\":\"e1\"}}}</TOOL_CALL>"
            )
        }
    });
    match parse_tool_response("ollama", &ollama_xml).unwrap() {
        LlmTurnOutcome::FinalText(text) => {
            assert!(text.contains("<tool_call>"));
        }
        other => {
            panic!("default parse_tool_response must treat XML echoes as FinalText, got {other:?}")
        }
    }

    // Opt-in structured-tool mode parses ONLY declared tools with object arguments.
    match parse_tool_response_with_options(
        "ollama",
        &ollama_xml,
        true,
        Some(&["read_ax_tree", "click"]),
    )
    .unwrap()
    {
        LlmTurnOutcome::ToolCalls { text, calls } => {
            assert_eq!(text.as_deref(), Some("Let me inspect the page."));
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[0].id, "ollama-xml-call-1");
            assert_eq!(calls[0].name, "read_ax_tree");
            assert_eq!(calls[0].arguments["tab_id"], "t1");
            assert_eq!(calls[1].id, "ollama-xml-call-2");
            assert_eq!(calls[1].name, "click");
            assert_eq!(calls[1].arguments["handle"], "e1");
        }
        other => panic!("expected ToolCalls, got {other:?}"),
    }

    // Undeclared tool inside opt-in XML fallback stays plain text (never executed).
    let undeclared_xml = json!({
        "message": {
            "role": "assistant",
            "content": "<tool_call>{\"name\":\"evil_exec\",\"arguments\":{\"cmd\":\"id\"}}</tool_call>"
        }
    });
    match parse_tool_response_with_options("ollama", &undeclared_xml, true, Some(&["read_ax_tree"]))
        .unwrap()
    {
        LlmTurnOutcome::FinalText(text) => assert!(text.contains("evil_exec")),
        other => panic!("undeclared tool call must remain FinalText, got {other:?}"),
    }

    // Non-object arguments inside opt-in XML fallback are rejected.
    let non_obj_xml = json!({
        "message": {
            "role": "assistant",
            "content": "<tool_call>{\"name\":\"click\",\"arguments\":[1,2,3]}</tool_call>"
        }
    });
    assert!(
        parse_tool_response_with_options("ollama", &non_obj_xml, true, Some(&["click"])).is_err()
    );

    // Malformed JSON inside <tool_call> returns an error when XML fallback is opted in.
    let bad_xml = json!({
        "message": {
            "role": "assistant",
            "content": "<tool_call>{not valid json}</tool_call>"
        }
    });
    assert!(parse_tool_response_with_options("ollama", &bad_xml, true, Some(&["click"])).is_err());

    // Ollama final text & thinking fallback
    let ollama_text = json!({
        "message": { "role": "assistant", "content": "<think>r</think>Done!" }
    });
    assert_eq!(
        parse_tool_response("ollama", &ollama_text).unwrap(),
        LlmTurnOutcome::FinalText("Done!".to_string())
    );
    let ollama_thinking = json!({
        "message": { "role": "assistant", "content": "", "thinking": "Thought only" }
    });
    assert_eq!(
        parse_tool_response("ollama", &ollama_thinking).unwrap(),
        LlmTurnOutcome::FinalText("Thought only".to_string())
    );

    // OpenAI-compatible tool_calls + final text + reasoning fallback
    let openai_calls = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_xyz",
                    "type": "function",
                    "function": {
                        "name": "type_text",
                        "arguments": "{\"handle\":\"e2\",\"text\":\"rust\"}"
                    }
                }]
            }
        }]
    });
    match parse_tool_response("openai", &openai_calls).unwrap() {
        LlmTurnOutcome::ToolCalls { text, calls } => {
            assert_eq!(text, None);
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].id, "call_xyz");
            assert_eq!(calls[0].name, "type_text");
            assert_eq!(calls[0].arguments["text"], "rust");
        }
        other => panic!("expected ToolCalls, got {other:?}"),
    }
    let openai_text = json!({
        "choices": [{ "message": { "role": "assistant", "content": "Finished." } }]
    });
    assert_eq!(
        parse_tool_response("openai", &openai_text).unwrap(),
        LlmTurnOutcome::FinalText("Finished.".to_string())
    );

    // Anthropic tool_use + text blocks + final text only
    let anth_calls = json!({
        "content": [
            { "type": "thinking", "thinking": "internal" },
            { "type": "text", "text": "Taking a screenshot." },
            {
                "type": "tool_use",
                "id": "toolu_123",
                "name": "screenshot",
                "input": { "tab_id": "t9" }
            }
        ]
    });
    match parse_tool_response("anthropic", &anth_calls).unwrap() {
        LlmTurnOutcome::ToolCalls { text, calls } => {
            assert_eq!(text.as_deref(), Some("Taking a screenshot."));
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].id, "toolu_123");
            assert_eq!(calls[0].name, "screenshot");
            assert_eq!(calls[0].arguments["tab_id"], "t9");
        }
        other => panic!("expected ToolCalls, got {other:?}"),
    }
    let anth_text = json!({
        "content": [{ "type": "text", "text": "All done." }]
    });
    assert_eq!(
        parse_tool_response("anthropic", &anth_text).unwrap(),
        LlmTurnOutcome::FinalText("All done.".to_string())
    );
    assert!(parse_tool_response("anthropic", &json!({ "content": [] })).is_err());
}

#[test]
fn ai_chat_with_tools_cancellable_retries_ollama_think_and_honors_cancel() {
    use aether_pilot::canonical_pilot_tools;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    let tools = canonical_pilot_tools();
    let msgs = vec![LlmTurnMessage::User("Open docs".to_string())];

    let cancel = AtomicBool::new(true);
    let err = ai_chat_with_tools_cancellable(
        "openai",
        "https://api.openai.com",
        "gpt-4o-mini",
        "sk-test",
        &msgs,
        &tools,
        Some(&cancel),
    )
    .unwrap_err();
    assert!(err.contains("cancelled"));

    // Preflight API key checks
    assert!(
        ai_chat_with_tools_cancellable("openai", "", "", "", &msgs, &tools, None)
            .unwrap_err()
            .contains("OpenAI API key")
    );
    assert!(
        ai_chat_with_tools_cancellable("anthropic", "", "", "", &msgs, &tools, None)
            .unwrap_err()
            .contains("Anthropic API key")
    );

    // Loopback Ollama HTTP 400 mentioning `think` retries without `think` and parses tool call
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for attempt in 0..2 {
            let (mut sock, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(sock.try_clone().unwrap());
            let mut content_len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut body_buf = vec![0u8; content_len];
            reader.read_exact(&mut body_buf).unwrap();
            let req_body = String::from_utf8_lossy(&body_buf);

            if attempt == 0 {
                assert!(req_body.contains("\"think\":false"));
                assert!(req_body.contains("\"stream\":false"));
                assert!(req_body.contains("\"list_tabs\""));
                let err_json = r#"{"error":"unknown field: think"}"#;
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    err_json.len(),
                    err_json
                );
                sock.write_all(resp.as_bytes()).unwrap();
            } else {
                assert!(!req_body.contains("\"think\""));
                assert!(req_body.contains("\"stream\":false"));
                let ok_json = r#"{"message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"list_tabs","arguments":{}}}]}}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    ok_json.len(),
                    ok_json
                );
                sock.write_all(resp.as_bytes()).unwrap();
            }
        }
    });

    let endpoint = format!("http://{addr}");
    match ai_chat_with_tools_cancellable("ollama", &endpoint, "qwen3.5:9b", "", &msgs, &tools, None)
        .unwrap()
    {
        LlmTurnOutcome::ToolCalls { text, calls } => {
            assert_eq!(text, None);
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].name, "list_tabs");
        }
        other => panic!("expected ToolCalls, got {other:?}"),
    }
    handle.join().unwrap();
}

fn minimal_png_bytes() -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    b.extend_from_slice(&13u32.to_be_bytes());
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&2u32.to_be_bytes());
    b.extend_from_slice(&3u32.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0]);
    b.extend_from_slice(&[0; 4]);
    b
}

fn minimal_jpeg_bytes() -> Vec<u8> {
    vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F']
}

fn minimal_webp_bytes() -> Vec<u8> {
    b"RIFF\x0c\x00\x00\x00WEBPVP8 ".to_vec()
}

#[test]
fn validate_image_attachments_normalizes_and_enforces_mime_magic_and_limits() {
    use base64::Engine;
    let std_b64 = base64::engine::general_purpose::STANDARD;

    // Empty is ok
    assert!(validate_image_attachments(&[]).unwrap().is_empty());

    // Valid PNG (with uppercase MIME, data URL prefix, and ASCII whitespace), JPEG, and WebP
    let png_b64 = std_b64.encode(minimal_png_bytes());
    let jpg_b64 = std_b64.encode(minimal_jpeg_bytes());
    let webp_b64 = std_b64.encode(minimal_webp_bytes());
    let inputs = vec![
        AiImageAttachment {
            mime_type: " IMAGE/PNG ".into(),
            base64_data: format!("data:image/png;base64, {} \r\n", png_b64),
            source_tab_id: Some("  tab-1  ".into()),
            width: Some(2),
            height: Some(3),
        },
        AiImageAttachment {
            mime_type: "image/jpeg".into(),
            base64_data: jpg_b64.clone(),
            source_tab_id: Some("   ".into()),
            width: None,
            height: None,
        },
        AiImageAttachment {
            mime_type: "image/webp".into(),
            base64_data: webp_b64.clone(),
            source_tab_id: None,
            width: Some(1),
            height: Some(1),
        },
    ];
    let out = validate_image_attachments(&inputs).expect("valid raster images");
    assert_eq!(out.len(), 3);
    assert_eq!(out[0].mime_type, "image/png");
    assert_eq!(out[0].base64_data, png_b64);
    assert_eq!(out[0].source_tab_id.as_deref(), Some("tab-1"));
    assert_eq!(out[1].mime_type, "image/jpeg");
    assert_eq!(out[1].base64_data, jpg_b64);
    assert_eq!(out[1].source_tab_id, None);
    assert_eq!(out[2].mime_type, "image/webp");
    assert_eq!(out[2].base64_data, webp_b64);

    // camelCase serialization omits None fields
    let serialized = serde_json::to_value(&out[1]).unwrap();
    assert_eq!(serialized["mimeType"], "image/jpeg");
    assert!(serialized.get("sourceTabId").is_none());
    assert!(serialized.get("width").is_none());
    assert!(serialized.get("height").is_none());

    // Unsupported MIME rejected
    assert!(validate_image_attachments(&[AiImageAttachment {
        mime_type: "image/svg+xml".into(),
        base64_data: std_b64.encode(b"<svg/>"),
        source_tab_id: None,
        width: None,
        height: None,
    }])
    .is_err());
    assert!(validate_image_attachments(&[AiImageAttachment {
        mime_type: "image/gif".into(),
        base64_data: std_b64.encode(b"GIF89a"),
        source_tab_id: None,
        width: None,
        height: None,
    }])
    .is_err());

    // Data-URL MIME mismatch rejected
    assert!(validate_image_attachments(&[AiImageAttachment {
        mime_type: "image/png".into(),
        base64_data: format!("data:image/jpeg;base64,{png_b64}"),
        source_tab_id: None,
        width: None,
        height: None,
    }])
    .is_err());

    // Magic-byte mismatches rejected
    assert!(validate_image_attachments(&[AiImageAttachment {
        mime_type: "image/png".into(),
        base64_data: jpg_b64.clone(),
        source_tab_id: None,
        width: None,
        height: None,
    }])
    .is_err());
    assert!(validate_image_attachments(&[AiImageAttachment {
        mime_type: "image/jpeg".into(),
        base64_data: png_b64.clone(),
        source_tab_id: None,
        width: None,
        height: None,
    }])
    .is_err());
    assert!(validate_image_attachments(&[AiImageAttachment {
        mime_type: "image/webp".into(),
        base64_data: std_b64.encode(b"RIFF\x04\x00\x00\x00AVI "),
        source_tab_id: None,
        width: None,
        height: None,
    }])
    .is_err());

    // > MAX_AI_IMAGE_ATTACHMENTS rejected
    let five: Vec<AiImageAttachment> = (0..=MAX_AI_IMAGE_ATTACHMENTS)
        .map(|_| AiImageAttachment {
            mime_type: "image/png".into(),
            base64_data: png_b64.clone(),
            source_tab_id: None,
            width: None,
            height: None,
        })
        .collect();
    assert!(validate_image_attachments(&five)
        .unwrap_err()
        .contains("Too many image attachments"));

    // > MAX_AI_IMAGE_DECODED_BYTES (4 MiB) single image rejected
    let mut oversized_png = minimal_png_bytes();
    oversized_png.resize(MAX_AI_IMAGE_DECODED_BYTES + 1, 0);
    assert!(validate_image_attachments(&[AiImageAttachment {
        mime_type: "image/png".into(),
        base64_data: std_b64.encode(&oversized_png),
        source_tab_id: None,
        width: None,
        height: None,
    }])
    .unwrap_err()
    .contains("4 MiB"));

    // > MAX_AI_IMAGE_TOTAL_DECODED_BYTES (10 MiB) cumulative rejected (3 x 3.5 MiB = 10.5 MiB)
    let mut chunk_png = minimal_png_bytes();
    chunk_png.resize(3 * 1024 * 1024 + 512 * 1024, 0);
    let chunk_b64 = std_b64.encode(&chunk_png);
    let three_big: Vec<AiImageAttachment> = (0..3)
        .map(|_| AiImageAttachment {
            mime_type: "image/png".into(),
            base64_data: chunk_b64.clone(),
            source_tab_id: None,
            width: None,
            height: None,
        })
        .collect();
    assert!(three_big.len() <= MAX_AI_IMAGE_ATTACHMENTS);
    assert!(
        chunk_png.len() <= MAX_AI_IMAGE_DECODED_BYTES
            && chunk_png.len() * 3 > MAX_AI_IMAGE_TOTAL_DECODED_BYTES
    );
    assert!(validate_image_attachments(&three_big)
        .unwrap_err()
        .contains("10 MiB"));
}

#[test]
fn build_provider_chat_request_body_shapes_legacy_and_multimodal_payloads() {
    let msgs = vec![
        ("system".to_string(), "Be concise".to_string()),
        ("user".to_string(), "First question".to_string()),
        ("assistant".to_string(), "First answer".to_string()),
        ("user".to_string(), "Describe this".to_string()),
    ];
    let att = vec![AiImageAttachment {
        mime_type: "image/png".into(),
        base64_data: "iVBORw0KGgo=".into(),
        source_tab_id: Some("tab-1".into()),
        width: Some(10),
        height: Some(20),
    }];

    // Empty attachments preserve exact legacy format for every provider
    let ollama_legacy =
        build_provider_chat_request_body("ollama", "llama3.2", &msgs, &[], true, true).unwrap();
    assert_eq!(ollama_legacy["think"], false);
    assert_eq!(ollama_legacy["stream"], true);
    assert_eq!(ollama_legacy["messages"][3]["content"], "Describe this");
    assert!(ollama_legacy["messages"][3].get("images").is_none());

    let openai_legacy =
        build_provider_chat_request_body("openai", "gpt-4o-mini", &msgs, &[], false, false)
            .unwrap();
    assert_eq!(openai_legacy["messages"][3]["content"], "Describe this");
    assert_eq!(openai_legacy["stream"], false);

    let anth_legacy =
        build_provider_chat_request_body("anthropic", "", &msgs, &[], true, false).unwrap();
    assert_eq!(anth_legacy["system"], "Be concise");
    assert_eq!(anth_legacy["stream"], true);
    assert_eq!(anth_legacy["messages"].as_array().unwrap().len(), 3);
    assert_eq!(anth_legacy["messages"][2]["content"], "Describe this");

    // Non-empty attachments attach ONLY to the LAST user message
    let ollama_vis =
        build_provider_chat_request_body("ollama", "qwen3.5:9b", &msgs, &att, false, false)
            .unwrap();
    assert!(ollama_vis.get("think").is_none());
    assert!(ollama_vis["messages"][1].get("images").is_none());
    assert_eq!(ollama_vis["messages"][3]["content"], "Describe this");
    assert_eq!(ollama_vis["messages"][3]["images"], json!(["iVBORw0KGgo="]));

    for compat in ["openai", "lmstudio", "llamacpp", "custom"] {
        let vis =
            build_provider_chat_request_body(compat, "gpt-4o", &msgs, &att, true, false).unwrap();
        assert_eq!(vis["messages"][1]["content"], "First question");
        assert_eq!(
            vis["messages"][3]["content"],
            json!([
                { "type": "text", "text": "Describe this" },
                { "type": "image_url", "image_url": { "url": "data:image/png;base64,iVBORw0KGgo=" } }
            ])
        );
    }

    let anth_vis = build_provider_chat_request_body(
        "anthropic",
        "claude-sonnet-4-20250514",
        &msgs,
        &att,
        false,
        false,
    )
    .unwrap();
    assert_eq!(anth_vis["system"], "Be concise");
    assert_eq!(anth_vis["messages"][0]["content"], "First question");
    assert_eq!(
        anth_vis["messages"][2]["content"],
        json!([
            {
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": "iVBORw0KGgo="
                }
            },
            { "type": "text", "text": "Describe this" }
        ])
    );

    // Rejects attachments when no user message exists
    let sys_only = vec![("system".to_string(), "sys".to_string())];
    for prov in ["ollama", "openai", "anthropic"] {
        assert!(
            build_provider_chat_request_body(prov, "", &sys_only, &att, false, false)
                .unwrap_err()
                .contains("user message")
        );
    }
}

#[test]
fn build_provider_chat_request_body_json_mode_sets_provider_hints_and_keeps_legacy_unchanged() {
    let msgs = vec![
        ("system".to_string(), "Return JSON.".to_string()),
        ("user".to_string(), "Compare monitors".to_string()),
    ];

    let ollama_legacy = build_provider_chat_request_body_with_options(
        "ollama",
        "qwen3.5:9b",
        &msgs,
        &[],
        false,
        true,
        false,
    )
    .unwrap();
    assert!(ollama_legacy.get("format").is_none());
    assert!(ollama_legacy.get("options").is_none());

    let ollama_json = build_provider_chat_request_body_with_options(
        "ollama",
        "qwen3.5:9b",
        &msgs,
        &[],
        false,
        true,
        true,
    )
    .unwrap();
    assert_eq!(ollama_json["format"], "json");
    assert_eq!(ollama_json["options"]["num_ctx"], 16384);
    assert_eq!(ollama_json["options"]["num_predict"], 2048);
    assert_eq!(ollama_json["options"]["temperature"], 0.2);

    // Dynamic num_ctx scales up on long non-JSON Ollama chats while leaving short chats untouched
    let medium_msgs = vec![("user".to_string(), "a".repeat(3_500))];
    let ollama_med = build_provider_chat_request_body_with_options(
        "ollama",
        "qwen3.5:9b",
        &medium_msgs,
        &[],
        false,
        true,
        false,
    )
    .unwrap();
    assert_eq!(ollama_med["options"]["num_ctx"], 16384);
    assert!(ollama_med.get("format").is_none());

    let large_msgs = vec![("user".to_string(), "a".repeat(15_000))];
    let ollama_large = build_provider_chat_request_body_with_options(
        "ollama",
        "qwen3.5:9b",
        &large_msgs,
        &[],
        false,
        true,
        false,
    )
    .unwrap();
    assert_eq!(ollama_large["options"]["num_ctx"], 24576);

    let openai_legacy = build_provider_chat_request_body_with_options(
        "openai",
        "gpt-4o-mini",
        &msgs,
        &[],
        false,
        false,
        false,
    )
    .unwrap();
    assert!(openai_legacy.get("response_format").is_none());

    let openai_json = build_provider_chat_request_body_with_options(
        "openai",
        "gpt-4o-mini",
        &msgs,
        &[],
        false,
        false,
        true,
    )
    .unwrap();
    assert_eq!(openai_json["response_format"]["type"], "json_object");

    let anth_legacy = build_provider_chat_request_body_with_options(
        "anthropic",
        "claude-sonnet-4-20250514",
        &msgs,
        &[],
        false,
        false,
        false,
    )
    .unwrap();
    assert_eq!(anth_legacy["max_tokens"], 1024);

    let anth_json = build_provider_chat_request_body_with_options(
        "anthropic",
        "claude-sonnet-4-20250514",
        &msgs,
        &[],
        false,
        false,
        true,
    )
    .unwrap();
    assert_eq!(anth_json["max_tokens"], 2048);
}
