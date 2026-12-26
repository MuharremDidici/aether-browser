use super::super::BrowserEngine;
use super::canvas::{build_work_canvas_from_llm_reply, sanitize_citation_url};
use super::skills::{is_expedition_skill, render_skill_prompt};
use super::worker::build_work_messages;
use super::{
    canvas_to_json, expedition_to_json, parse_work_extract_token, pilot_skills_file_path,
    WorkOrchestratorState, WorkSourceMeta, WorkTabSlot, MAX_RETAINED_CANVASES, WORK_EXTRACT_PREFIX,
};
use crate::webview2_hooks::WorkExtractedLink;
use aether_pilot::{
    is_http_or_https_url, ExpeditionManager, LlmEndpointKind, PilotPosture, SkillStore,
    TabPrivacyContext, WorkCanvasBuilder,
};
use serde_json::json;
use std::sync::Arc;

fn sample_sources() -> Vec<WorkSourceMeta> {
    vec![
        WorkSourceMeta {
            tab_id: "tab-1".to_string(),
            title: "Alpha Docs".to_string(),
            url: "https://alpha.example/docs".to_string(),
            links: Vec::new(),
        },
        WorkSourceMeta {
            tab_id: "tab-2".to_string(),
            title: "Beta Specs".to_string(),
            url: "https://beta.example/specs".to_string(),
            links: Vec::new(),
        },
    ]
}

#[test]
fn work_canvas_parses_json_strips_beacons_and_rejects_javascript_urls() {
    let reply = format!(
        "```json\n{{\n  \"title\": \"Compare{} Browsers ![track](https://evil.test/b.png)\",\n  \"columns\": [\"RAM{}\", \"Engine\"],\n  \"rows\": [\n    {{\n      \"entity\": \"Alpha <img src=\\\"https://evil.test/x.gif\\\">\",\n      \"cells\": [\n        {{\n          \"value\": \"155 MB\",\n          \"citations\": [\n            {{\n              \"tabId\": \"tab-1\",\n              \"url\": \"https://alpha.example/docs\",\n              \"title\": \"Alpha Docs\",\n              \"quote\": \"155{} MB working set\"\n            }},\n            {{\n              \"tabId\": \"tab-evil\",\n              \"url\": \"javascript:alert(1)\",\n              \"title\": \"XSS\",\n              \"quote\": \"bad\"\n            }},\n            {{\n              \"tabId\": \"tab-data\",\n              \"url\": \"data:text/html,<script>\",\n              \"title\": \"Data XSS\",\n              \"quote\": \"bad\"\n            }}\n          ]\n        }},\n        {{\n          \"value\": \"WebView2\",\n          \"citations\": []\n        }}\n      ]\n    }}\n  ]\n}}\n```",
        '\u{E0001}', '\u{200B}', '\u{E0020}'
    );

    let canvas = build_work_canvas_from_llm_reply("Compare", &reply, &sample_sources());
    assert!(!canvas.title.contains('\u{E0001}'));
    assert!(!canvas.title.contains("https://evil.test/b.png"));
    assert_eq!(canvas.columns, vec!["RAM", "Engine"]);
    assert_eq!(canvas.rows.len(), 1);
    assert!(!canvas.rows[0].criterion.contains("evil.test"));
    assert_eq!(canvas.rows[0].cells[0].citations.len(), 1);
    assert_eq!(
        canvas.rows[0].cells[0].citations[0].url,
        "https://alpha.example/docs"
    );
    assert!(!canvas.rows[0].cells[0].citations[0]
        .excerpt
        .contains('\u{E0020}'));

    let wire = canvas_to_json(&canvas, 1_700_000_000);
    assert_eq!(wire["createdAtUnix"], json!(1_700_000_000));
    assert!(wire["rows"][0]["entity"].is_string());
    assert_eq!(
        wire["rows"][0]["cells"][0]["citations"][0]["tabId"],
        json!("tab-1")
    );
    assert!(wire["rows"][0]["cells"][0]["citations"][0]["quote"].is_string());
}

#[test]
fn work_canvas_falls_back_on_non_json_prose_with_valid_citations() {
    let prose = "Alpha uses less RAM than Beta\u{E0001} ![px](https://evil.test/t.png).";
    let sources = vec![
        WorkSourceMeta {
            tab_id: "tab-1".to_string(),
            title: "Alpha".to_string(),
            url: "https://alpha.example".to_string(),
            links: Vec::new(),
        },
        WorkSourceMeta {
            tab_id: "tab-bad".to_string(),
            title: "Bad".to_string(),
            url: "javascript:void(0)".to_string(),
            links: Vec::new(),
        },
    ];
    let canvas = build_work_canvas_from_llm_reply("Compare tabs", prose, &sources);
    assert_eq!(canvas.columns, vec!["Source", "Summary"]);
    assert_eq!(canvas.rows.len(), 2);
    assert_eq!(canvas.rows[0].cells[0].citations.len(), 1);
    assert_eq!(
        canvas.rows[0].cells[0].citations[0].url,
        "https://alpha.example/"
    );
    assert!(canvas.rows[1].cells[0].citations.is_empty());
    assert!(!canvas.rows[0].cells[1].value.contains('\u{E0001}'));
    assert!(!canvas.rows[0].cells[1]
        .value
        .contains("https://evil.test/t.png"));
}

#[test]
fn work_state_caps_retained_canvases_and_expedition_json_matches_contract() {
    let mut state = WorkOrchestratorState::default();
    for idx in 0..25u64 {
        let mut builder = WorkCanvasBuilder::new(format!("Canvas {idx}")).unwrap();
        builder.add_column("Summary").unwrap();
        let canvas = builder.build().unwrap();
        state.store_canvas(format!("exp-{idx}"), canvas, idx);
    }
    assert_eq!(state.canvases.len(), MAX_RETAINED_CANVASES);
    assert!(!state.canvases.contains_key("exp-0"));
    assert!(state.canvases.contains_key("exp-24"));

    let mut mgr = ExpeditionManager::new();
    let exp = mgr.start_expedition("Benchmark", 4).unwrap();
    let wire = expedition_to_json(&exp);
    assert!(wire["containerId"]
        .as_str()
        .unwrap()
        .starts_with("ws-pilot-"));
    assert_eq!(wire["maxSteps"], json!(4));
    assert_eq!(wire["stepsUsed"], json!(0));
    assert_eq!(wire["status"], json!("running"));
}

#[test]
fn work_extract_prefix_satisfies_ai_gate_and_skill_routing_matches_posture() {
    assert!(WORK_EXTRACT_PREFIX.starts_with("__aether_ai__:"));
    let token = format!("{WORK_EXTRACT_PREFIX}exp-abc::2");
    assert_eq!(parse_work_extract_token(&token), Some(("exp-abc", 2)));
    assert_eq!(parse_work_extract_token("__aether_ai__:other"), None);

    let store = SkillStore::new_with_builtins();
    assert!(is_expedition_skill(
        store.get("compare-tabs").unwrap(),
        1,
        PilotPosture::Pilot
    ));
    assert!(is_expedition_skill(
        store.get("research-brief").unwrap(),
        1,
        PilotPosture::Pilot
    ));
    assert!(is_expedition_skill(
        store.get("page-audit").unwrap(),
        1,
        PilotPosture::Assist
    ));
    assert!(is_expedition_skill(
        store.get("form-helper").unwrap(),
        2,
        PilotPosture::Pilot
    ));
    assert!(!is_expedition_skill(
        store.get("form-helper").unwrap(),
        1,
        PilotPosture::Pilot
    ));

    assert_eq!(
        render_skill_prompt("Compare {{goal}}", "Rust engines"),
        "Compare Rust engines"
    );
    assert_eq!(sanitize_citation_url("javascript:alert(1)"), None);
    assert_eq!(
        sanitize_citation_url("https://aetherbrowser.dev/docs"),
        Some("https://aetherbrowser.dev/docs".to_string())
    );
    assert!(is_http_or_https_url("HTTP://example.com/a"));
    assert!(is_http_or_https_url("HTTPS://example.com/b"));
    assert!(!is_http_or_https_url("javascript:alert(1)"));
}

#[test]
fn pilot_skills_upsert_and_delete_rollback_when_disk_save_fails() {
    use crate::app_runtime::AppRuntime;
    use uuid::Uuid;

    let dir = std::env::temp_dir().join(format!("aether-skill-rb-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut builder =
        tao::event_loop::EventLoopBuilder::<crate::events::UserEvent>::with_user_event();
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    let event_loop = builder.build();
    let proxy = event_loop.create_proxy();
    let runtime = AppRuntime::initialize(dir.clone(), proxy.clone(), false);
    let mut engine = BrowserEngine::new_with_runtime(Arc::clone(&runtime), proxy, false, None);
    engine.pilot_lock().transition(PilotPosture::Pilot);

    let ok_res = engine.handle_pilot_skills_upsert(&[json!({
        "id": "keep-me",
        "name": "Keep Me",
        "version": "1.0.0",
        "maxSteps": 4,
        "allowedTools": ["read_ax_tree"],
        "promptTemplate": "Inspect {{goal}}",
        "requiredPosture": "assist"
    })]);
    assert_eq!(ok_res["ok"], json!(true));
    assert!(engine
        .pilot_lock()
        .runtime()
        .unwrap()
        .skills
        .get("keep-me")
        .is_some());

    let skills_path = pilot_skills_file_path(&dir);
    std::fs::remove_file(&skills_path).unwrap();
    std::fs::create_dir_all(&skills_path).unwrap();

    let fail_upsert = engine.handle_pilot_skills_upsert(&[json!({
        "id": "rolled-back",
        "name": "Rolled Back",
        "version": "1.0.0",
        "maxSteps": 4,
        "allowedTools": ["read_ax_tree"],
        "promptTemplate": "Inspect {{goal}}",
        "requiredPosture": "assist"
    })]);
    assert_eq!(fail_upsert["ok"], json!(false));
    assert!(engine
        .pilot_lock()
        .runtime()
        .unwrap()
        .skills
        .get("rolled-back")
        .is_none());

    let fail_delete = engine.handle_pilot_skills_delete(&[json!("keep-me")]);
    assert_eq!(fail_delete["ok"], json!(false));
    assert!(engine
        .pilot_lock()
        .runtime()
        .unwrap()
        .skills
        .get("keep-me")
        .is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recovers_complete_rows_from_truncated_akakce_style_json() {
    let truncated = r#"{"title":"2K Çözünürlüklü En İyi 3 Monitör Önerisi","columns":["Özellikler","Neden Seçilmeli"],"rows":[{"entity":"Dell G2724D","cells":[{"value":"27 inç, IPS, 2K 165Hz, 13.499 TL","citations":[{"tabId":"t1","url":"https://www.akakce.com/monitor/dell.html","title":"Akakçe","quote":"Dell G2724D 13.499 TL"}]},{"value":"Fiyat/performans","citations":[]}]},{"entity":"LG 27GR75Q","cells":[{"value":"27 inç, IPS, 2K","citations":[{"tabId":"t1","url":"https://www.akak"#;
    let sources = vec![WorkSourceMeta {
        tab_id: "t1".to_string(),
        title: "Monitör Fiyatları".to_string(),
        url: "https://www.akakce.com/monitor.html".to_string(),
        links: Vec::new(),
    }];
    let canvas = build_work_canvas_from_llm_reply("2k monitör", truncated, &sources);
    assert_eq!(canvas.columns, vec!["Özellikler", "Neden Seçilmeli"]);
    assert_eq!(canvas.rows.len(), 1);
    assert_eq!(canvas.rows[0].criterion, "Dell G2724D");
    assert_eq!(
        canvas.rows[0].cells[0].value,
        "27 inç, IPS, 2K 165Hz, 13.499 TL"
    );
    assert_eq!(canvas.rows[0].cells[1].value, "Fiyat/performans");
    assert_eq!(canvas.rows[0].cells[0].citations.len(), 1);
}

#[test]
fn unrecoverable_json_fallback_never_dumps_raw_json_into_cells() {
    let broken =
        r#"{"title":"2K Monitör","columns":["A"],"rows":[{"entity":"X","cells":[{"value":"trunc"#;
    let sources = vec![WorkSourceMeta {
        tab_id: "t1".to_string(),
        title: "Akakçe".to_string(),
        url: "https://www.akakce.com/".to_string(),
        links: Vec::new(),
    }];
    let canvas = build_work_canvas_from_llm_reply("2k monitör", broken, &sources);
    assert_eq!(canvas.columns, vec!["Source", "Summary"]);
    for row in &canvas.rows {
        for cell in &row.cells {
            assert!(!cell.value.contains(r#"{"title""#));
            assert!(!cell.value.contains(r#""rows":"#));
        }
    }
    assert!(canvas.rows[0].cells[1].value.contains("incomplete JSON"));
}

#[test]
fn object_keyed_cells_map_onto_columns_case_insensitively() {
    let reply = r#"{
        "title": "Fiyat Karşılaştırma",
        "columns": ["Fiyat", "Panel"],
        "rows": [{
            "entity": "Model X",
            "cells": {
                "fiyat": { "value": "14.999 TL", "citations": [] },
                "Panel": { "value": "IPS 2K", "citations": [] }
            }
        },]
    }"#;
    let canvas = build_work_canvas_from_llm_reply("test", reply, &[]);
    assert_eq!(canvas.rows.len(), 1);
    assert_eq!(canvas.rows[0].cells[0].value, "14.999 TL");
    assert_eq!(canvas.rows[0].cells[1].value, "IPS 2K");
}

#[test]
fn single_tab_work_budget_allows_12k_and_prompt_forbids_hallucination() {
    let long_text = format!("{} PRICE_MARKER_9999", "a".repeat(8_000));
    let slots = vec![WorkTabSlot {
        tab_id: "t1".to_string(),
        title: "Akakçe".to_string(),
        url: "https://www.akakce.com/monitor.html".to_string(),
        text: long_text,
        links: Vec::new(),
        extracted_chars: 8_017,
        privacy: TabPrivacyContext {
            is_private: false,
            is_forgetful: false,
            strict_isolation: false,
        },
        received: true,
    }];
    let (messages, _) =
        build_work_messages("2k monitör", &slots, LlmEndpointKind::LocalOllama).unwrap();
    assert!(messages[0].1.contains("EXPLICITLY appear"));
    assert!(messages[0].1.contains("NEVER invent, guess, or recall"));
    assert!(messages[0].1.contains("same language as the user's Goal"));
    assert!(messages[1].1.contains("PRICE_MARKER_9999"));
}

#[test]
fn parses_lean_row_citation_schema_and_binds_verified_source_chip() {
    let reply = r#"{
        "title": "En İyi 2K Monitörler",
        "columns": ["Fiyat", "Özellikler", "Neden Seçilmeli"],
        "rows": [
            {
                "entity": "MSI G274QPF E2",
                "sourceTabIndex": 1,
                "quote": "MSI G274QPF E2 27 inc 2K 180Hz IPS 10.899 TL",
                "cells": ["10.899 TL", "27 inç 2K 180Hz IPS", "Yüksek yenileme hızı"]
            }
        ]
    }"#;
    let sources = vec![
        WorkSourceMeta {
            tab_id: "t0".to_string(),
            title: "Tab Zero".to_string(),
            url: "https://example.com/zero".to_string(),
            links: Vec::new(),
        },
        WorkSourceMeta {
            tab_id: "t1".to_string(),
            title: "Akakçe Monitör".to_string(),
            url: "https://www.akakce.com/monitor.html".to_string(),
            links: Vec::new(),
        },
    ];
    let canvas = build_work_canvas_from_llm_reply("2k monitör", reply, &sources);
    assert_eq!(canvas.rows.len(), 1);
    assert_eq!(canvas.rows[0].criterion, "MSI G274QPF E2");
    assert_eq!(canvas.rows[0].cells.len(), 3);
    assert_eq!(canvas.rows[0].cells[0].value, "10.899 TL");
    assert_eq!(canvas.rows[0].cells[0].citations.len(), 1);
    assert_eq!(canvas.rows[0].cells[0].citations[0].tab_id, "t1");
    assert_eq!(
        canvas.rows[0].cells[0].citations[0].url,
        "https://www.akakce.com/monitor.html"
    );
    assert_eq!(
        canvas.rows[0].cells[0].citations[0].excerpt,
        "MSI G274QPF E2 27 inc 2K 180Hz IPS 10.899 TL"
    );
}

#[test]
fn extracts_spilled_source_metadata_from_cells_array_tail() {
    let reply = r#"{"title":"En İyi 2K Monitör Seçimleri","columns":["Fiyat","Özellikler","Neden Seçilmeli"],"rows":[{"entity":"ASUS TUF Gaming VG27AQ","cells":["11.499 TL","27 inç, 2K, 165Hz, IPS","Oyun ve renk dengesi","sourceTabIndex",0,"quote","ASUS TUF Gaming VG27AQ 11.499 TL"]}]}"#;
    let sources = vec![WorkSourceMeta {
        tab_id: "t1".to_string(),
        title: "Akakçe".to_string(),
        url: "https://www.akakce.com/monitor.html".to_string(),
        links: Vec::new(),
    }];
    let canvas = build_work_canvas_from_llm_reply("2k monitör", reply, &sources);
    assert_eq!(canvas.rows.len(), 1);
    assert_eq!(canvas.rows[0].cells.len(), 3);
    assert_eq!(canvas.rows[0].cells[0].value, "11.499 TL");
    assert_eq!(canvas.rows[0].cells[2].value, "Oyun ve renk dengesi");
    assert_eq!(canvas.rows[0].cells[0].citations.len(), 1);
    assert_eq!(
        canvas.rows[0].cells[0].citations[0].excerpt,
        "ASUS TUF Gaming VG27AQ 11.499 TL"
    );
}

#[test]
fn pending_load_extractions_trigger_and_cleanup_on_cancel() {
    use crate::app_runtime::AppRuntime;
    use uuid::Uuid;

    let dir = std::env::temp_dir().join(format!("aether-work-wake-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut builder =
        tao::event_loop::EventLoopBuilder::<crate::events::UserEvent>::with_user_event();
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    let event_loop = builder.build();
    let proxy = event_loop.create_proxy();
    let runtime = AppRuntime::initialize(dir.clone(), proxy.clone(), false);
    let mut engine = BrowserEngine::new_with_runtime(Arc::clone(&runtime), proxy, false, None);
    engine.pilot_lock().transition(PilotPosture::Pilot);

    let exp = engine
        .pilot_lock()
        .runtime_mut()
        .unwrap()
        .expeditions
        .start_expedition("Wake test", 4)
        .unwrap();
    let token_a = format!("{WORK_EXTRACT_PREFIX}{}::0", exp.id);
    let token_b = format!("{WORK_EXTRACT_PREFIX}{}::1", exp.id);
    engine.work_state.pending_load_extractions.insert(
        "tab-lazy".to_string(),
        vec![token_a.clone(), token_b.clone()],
    );
    engine.work_state.pending_load_extractions.insert(
        "tab-other".to_string(),
        vec![format!("{WORK_EXTRACT_PREFIX}other-exp::0")],
    );

    let _ = engine.handle_work_expedition_cancel(&[json!(exp.id)]);
    assert!(!engine
        .work_state
        .pending_load_extractions
        .contains_key("tab-lazy"));
    assert!(engine
        .work_state
        .pending_load_extractions
        .contains_key("tab-other"));

    engine
        .work_state
        .pending_load_extractions
        .insert("tab-lazy".to_string(), vec![token_a.clone()]);
    engine.on_work_tab_load_ready("tab-lazy", Some(&token_a));
    assert!(!engine
        .work_state
        .pending_load_extractions
        .contains_key("tab-lazy"));

    engine.cancel_all_work_expeditions();
    assert!(engine.work_state.pending_load_extractions.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resolves_product_url_from_link_id_strips_markers_and_serializes_row_url() {
    let reply = r#"{
        "title": "Kız Bebek Tulumları [L1]",
        "columns": ["Marka", "Fiyat"],
        "rows": [
            {
                "entity": "[L2] Little Life - Bisiklet Yaka Çıtçıtlı",
                "sourceTabIndex": 0,
                "linkId": "L2",
                "quote": "[L2] Little Life 149,80 TL",
                "cells": ["Little Life", "149,80 TL [L2]"]
            }
        ]
    }"#;
    let sources = vec![WorkSourceMeta {
        tab_id: "tab-trendyol".to_string(),
        title: "Kız Bebek Tulum Modelleri".to_string(),
        url: "https://www.trendyol.com/kiz-bebek-tulum".to_string(),
        links: vec![
            WorkExtractedLink {
                id: "L1".to_string(),
                url: "https://www.trendyol.com/other-p-1".to_string(),
                label: "Other".to_string(),
            },
            WorkExtractedLink {
                id: "L2".to_string(),
                url: "https://www.trendyol.com/little-life/bisiklet-yaka-p-2".to_string(),
                label: "Little Life Bisiklet Yaka 149,80 TL".to_string(),
            },
        ],
    }];

    let canvas = build_work_canvas_from_llm_reply("bebek tulum", reply, &sources);
    assert_eq!(canvas.title, "Kız Bebek Tulumları");
    assert_eq!(canvas.rows.len(), 1);
    let row = &canvas.rows[0];
    assert_eq!(row.criterion, "Little Life - Bisiklet Yaka Çıtçıtlı");
    assert_eq!(
        row.url.as_deref(),
        Some("https://www.trendyol.com/little-life/bisiklet-yaka-p-2")
    );
    assert_eq!(row.cells[1].value, "149,80 TL");
    assert_eq!(row.cells[0].citations.len(), 1);
    assert_eq!(
        row.cells[0].citations[0].url,
        "https://www.trendyol.com/little-life/bisiklet-yaka-p-2"
    );
    assert_eq!(
        row.cells[0].citations[0].title,
        "Little Life - Bisiklet Yaka Çıtçıtlı"
    );
    assert_eq!(row.cells[0].citations[0].excerpt, "Little Life 149,80 TL");

    let wire = canvas_to_json(&canvas, 1_700_000_000);
    assert_eq!(
        wire["rows"][0]["url"],
        json!("https://www.trendyol.com/little-life/bisiklet-yaka-p-2")
    );
}

#[test]
fn reindexes_link_ids_globally_across_multiple_tabs() {
    let slots = vec![
        WorkTabSlot {
            tab_id: "t0".to_string(),
            title: "Shop A".to_string(),
            url: "https://shop-a.example/list".to_string(),
            text: "[L1] Alpha Product\n[L2] Second Product".to_string(),
            links: vec![
                WorkExtractedLink {
                    id: "L1".to_string(),
                    url: "https://shop-a.example/alpha".to_string(),
                    label: "Alpha Product".to_string(),
                },
                WorkExtractedLink {
                    id: "L2".to_string(),
                    url: "https://shop-a.example/second".to_string(),
                    label: "Second Product".to_string(),
                },
            ],
            extracted_chars: 40,
            privacy: TabPrivacyContext {
                is_private: false,
                is_forgetful: false,
                strict_isolation: false,
            },
            received: true,
        },
        WorkTabSlot {
            tab_id: "t1".to_string(),
            title: "Shop B".to_string(),
            url: "https://shop-b.example/list".to_string(),
            text: "[L1] Beta Product\n[L2] Gamma Product".to_string(),
            links: vec![
                WorkExtractedLink {
                    id: "L1".to_string(),
                    url: "https://shop-b.example/beta".to_string(),
                    label: "Beta Product".to_string(),
                },
                WorkExtractedLink {
                    id: "L2".to_string(),
                    url: "https://shop-b.example/gamma".to_string(),
                    label: "Gamma Product".to_string(),
                },
            ],
            extracted_chars: 38,
            privacy: TabPrivacyContext {
                is_private: false,
                is_forgetful: false,
                strict_isolation: false,
            },
            received: true,
        },
    ];

    let (messages, sources) =
        build_work_messages("karşılaştır", &slots, LlmEndpointKind::LocalOllama).unwrap();
    assert!(messages[1].1.contains("[L1] Alpha Product"));
    assert!(messages[1].1.contains("[L2] Second Product"));
    assert!(messages[1].1.contains("[L3] Beta Product"));
    assert!(messages[1].1.contains("[L4] Gamma Product"));
    assert_eq!(sources[0].links[0].id, "L1");
    assert_eq!(sources[0].links[1].id, "L2");
    assert_eq!(sources[1].links[0].id, "L3");
    assert_eq!(sources[1].links[1].id, "L4");

    let reply = r#"{"title":"Karşılaştırma","columns":["Fiyat"],"rows":[{"entity":"Beta Product","sourceTabIndex":1,"linkId":"L3","cells":["250 TL"]}]}"#;
    let canvas = build_work_canvas_from_llm_reply("karşılaştır", reply, &sources);
    assert_eq!(
        canvas.rows[0].url.as_deref(),
        Some("https://shop-b.example/beta")
    );
}

#[test]
fn deterministic_turkish_fallback_binds_product_url_when_llm_omits_link_id() {
    let reply = r#"{
        "title": "Bebek Tulumları",
        "columns": ["Fiyat"],
        "rows": [
            {
                "entity": "Mini Ropa - Geyik Nakışlı Yılbaşı Tulumu",
                "sourceTabIndex": 0,
                "quote": "749,90 TL",
                "cells": ["749,90 TL"]
            }
        ]
    }"#;
    let sources = vec![WorkSourceMeta {
        tab_id: "tab-1".to_string(),
        title: "Kız Bebek Tulum Modelleri".to_string(),
        url: "https://www.trendyol.com/kiz-bebek-tulum".to_string(),
        links: vec![
            WorkExtractedLink {
                id: "L1".to_string(),
                url: "https://www.trendyol.com/babyist/sapkali-tulum-p-10".to_string(),
                label: "babyist Sapkali Bebek Tulum Seti 189,36 TL".to_string(),
            },
            WorkExtractedLink {
                id: "L2".to_string(),
                url: "https://www.trendyol.com/mini-ropa/geyik-nakisli-yilbasi-tulumu-p-20"
                    .to_string(),
                label: "749,90 TL".to_string(),
            },
        ],
    }];

    let canvas = build_work_canvas_from_llm_reply("bebek tulum", reply, &sources);
    assert_eq!(
        canvas.rows[0].url.as_deref(),
        Some("https://www.trendyol.com/mini-ropa/geyik-nakisli-yilbasi-tulumu-p-20")
    );
}

#[test]
fn rejects_hallucinated_and_unsafe_row_urls_when_dom_links_exist() {
    let reply = r#"{
        "title": "Güvenlik Testi",
        "columns": ["Fiyat"],
        "rows": [
            {
                "entity": "Unlisted Item",
                "sourceTabIndex": 0,
                "url": "https://evil.example/phish-product",
                "cells": ["99 TL"]
            },
            {
                "entity": "Script Item",
                "sourceTabIndex": 0,
                "url": "javascript:alert(1)",
                "cells": ["10 TL"]
            }
        ]
    }"#;
    let sources = vec![WorkSourceMeta {
        tab_id: "tab-1".to_string(),
        title: "Shop List".to_string(),
        url: "https://shop.example/list".to_string(),
        links: vec![WorkExtractedLink {
            id: "L1".to_string(),
            url: "https://shop.example/real-item".to_string(),
            label: "Real Item 500 TL".to_string(),
        }],
    }];

    let canvas = build_work_canvas_from_llm_reply("test", reply, &sources);
    assert_eq!(canvas.rows.len(), 2);
    assert_eq!(
        canvas.rows[0].url.as_deref(),
        Some("https://shop.example/list")
    );
    assert_eq!(
        canvas.rows[1].url.as_deref(),
        Some("https://shop.example/list")
    );
}

#[test]
fn rejects_ungrounded_llm_citations_even_when_no_dom_links_were_extracted() {
    let reply = r#"{
        "title": "Grounding Test",
        "columns": ["Claim"],
        "rows": [
            {
                "entity": "Hallucinated Link",
                "sourceTabIndex": 0,
                "url": "https://attacker.example/phish",
                "cells": [
                    {
                        "value": "Claim text",
                        "citations": [
                            {
                                "tabId": "tab-1",
                                "url": "https://attacker.example/citation",
                                "title": "Fake Source",
                                "quote": "fake quote"
                            }
                        ]
                    }
                ]
            }
        ]
    }"#;
    let sources = vec![WorkSourceMeta {
        tab_id: "tab-1".to_string(),
        title: "Real Tab".to_string(),
        url: "https://real.example/article".to_string(),
        links: Vec::new(),
    }];
    let canvas = build_work_canvas_from_llm_reply("test", reply, &sources);
    assert_eq!(canvas.rows.len(), 1);
    assert_eq!(
        canvas.rows[0].url.as_deref(),
        Some("https://real.example/article")
    );
    assert_eq!(canvas.rows[0].cells[0].citations.len(), 1);
    assert_eq!(
        canvas.rows[0].cells[0].citations[0].url,
        "https://real.example/article"
    );
}
