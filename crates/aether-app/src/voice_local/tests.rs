use super::*;

static VOICE_TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether-voice-test-{tag}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn valid_minimal_wav() -> Vec<u8> {
    let mut wav = Vec::with_capacity(44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&36u32.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&16000u32.to_le_bytes());
    wav.extend_from_slice(&32000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&0u32.to_le_bytes());
    wav
}

#[test]
fn default_state_is_off_and_local_only() {
    let state = VoiceSessionState::default();
    assert!(!state.enabled);
    assert!(!state.capturing);
    assert!(state.local_only);
    assert_eq!(state.model_id, DEFAULT_VOICE_MODEL_ID);
    assert!(!state.model_installed);
    assert!(!state.binary_available);
    assert!(state.model_path.is_none());
    assert!(state.last_transcript.is_none());
    assert!(state.error.is_none());
}

#[test]
fn allowlist_and_path_traversal_rejection() {
    for model in ALLOWED_VOICE_MODELS {
        assert_eq!(validate_voice_model_id(model).unwrap(), *model);
    }
    assert!(validate_voice_model_id("../ggml-base.en.bin").is_err());
    assert!(validate_voice_model_id("..\\ggml-base.en.bin").is_err());
    assert!(validate_voice_model_id("sub/ggml-base.en.bin").is_err());
    assert!(validate_voice_model_id("sub\\ggml-base.en.bin").is_err());
    assert!(validate_voice_model_id("ggml-large-evil.bin").is_err());
    assert!(validate_voice_model_id("ggml-base.en.bin\0.txt").is_err());
    assert!(validate_voice_model_id("").is_err());
    assert!(is_allowed_model_download_url(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin"
    ));
    assert!(!is_allowed_model_download_url(
        "http://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin"
    ));
    assert!(!is_allowed_model_download_url(
        "https://evil.example/model.bin"
    ));
}

#[test]
fn pure_mode_fails_closed_and_zeroes_buffers() {
    let _test_guard = VOICE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut guard = ZeroedBytes(vec![0xAAu8; 64]);
    guard.zero_and_clear();
    assert!(guard.0.is_empty());

    let dir = temp_test_dir("pure");
    with_controller(|ctrl| {
        ctrl.enabled = true;
        ctrl.capturing = true;
        ctrl.last_transcript = Some("secret".to_string());
        ctrl.audio_buffer = Some(ZeroedBytes(vec![0x42u8; 32]));
    });

    shutdown_voice_on_pure();
    let status = voice_status(&dir, true);
    assert_eq!(status["ok"], true);
    assert_eq!(status["state"]["enabled"], false);
    assert_eq!(status["state"]["capturing"], false);
    assert_eq!(status["state"]["localOnly"], true);
    assert!(status["state"]["lastTranscript"].is_null());

    let (start_resp, ev) = voice_start(&dir, true, &[json!({ "modelId": "ggml-tiny.en.bin" })]);
    assert_eq!(start_resp["ok"], false);
    assert_eq!(start_resp["state"]["localOnly"], true);
    assert_eq!(start_resp["state"]["enabled"], false);
    assert!(ev.is_none());

    let dl_resp = voice_model_download(&dir, true, &[json!({ "modelId": "ggml-tiny.en.bin" })]);
    assert_eq!(dl_resp["ok"], false);
    assert_eq!(dl_resp["installed"], false);
    assert_eq!(dl_resp["state"]["localOnly"], true);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_binary_or_model_returns_clean_offline_error_and_keeps_local_only() {
    let _test_guard = VOICE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_test_dir("missing");
    let verify = voice_model_download(
        &dir,
        false,
        &[json!({ "modelId": "ggml-tiny.en.bin", "verifyOnly": true })],
    );
    assert_eq!(verify["ok"], true);
    assert_eq!(verify["installed"], false);
    assert_eq!(verify["state"]["localOnly"], true);

    let (resp, ev) = voice_start(&dir, false, &[json!({ "modelId": "ggml-tiny.en.bin" })]);
    assert_eq!(resp["ok"], false);
    assert_eq!(resp["error"], MISSING_VOICE_ASSETS_ERROR);
    assert_eq!(resp["state"]["localOnly"], true);
    assert_eq!(resp["state"]["enabled"], false);
    assert_eq!(resp["state"]["capturing"], false);
    assert!(ev.is_none());

    let stopped = voice_stop(&dir);
    assert_eq!(stopped["ok"], true);
    assert_eq!(stopped["state"]["capturing"], false);
    assert_eq!(stopped["state"]["localOnly"], true);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wav_validation_and_size_cap_enforce_riff_wave_and_10_mib_limit() {
    let wav = valid_minimal_wav();
    let b64 = base64::engine::general_purpose::STANDARD.encode(&wav);
    let decoded = decode_wav_base64_zeroed(&b64).expect("valid wav accepted");
    assert_eq!(decoded.as_slice(), wav.as_slice());

    let bad_b64 = base64::engine::general_purpose::STANDARD.encode(b"NOT_A_WAV_FILE_12345");
    assert!(decode_wav_base64_zeroed(&bad_b64).is_err());

    let too_short_b64 = base64::engine::general_purpose::STANDARD.encode(b"RIFF");
    assert!(decode_wav_base64_zeroed(&too_short_b64).is_err());

    assert!(validate_wav_header(&vec![0u8; MAX_AUDIO_WAV_BYTES + 1]).is_err());

    let max_b64 = MAX_AUDIO_WAV_BYTES.div_ceil(3) * 4;
    let huge_b64 = "A".repeat(max_b64 + 4);
    assert!(decode_wav_base64_zeroed(&huge_b64).is_err());

    assert!(decode_wav_base64_zeroed("   ").is_err());
}

#[test]
fn voice_start_without_wav_payload_fails_honestly_without_faking_capture() {
    let _test_guard = VOICE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_test_dir("no-wav");
    let models_dir = dir.join(VOICE_MODELS_DIR);
    fs::create_dir_all(&models_dir).expect("create models dir");
    fs::write(models_dir.join("ggml-tiny.en.bin"), b"stub-model").expect("write model");
    let bin_name = if cfg!(windows) {
        "whisper-cli.exe"
    } else {
        "whisper-cli"
    };
    let bin_path = models_dir.join(bin_name);
    fs::write(&bin_path, b"stub-bin").expect("write bin");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&bin_path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin_path, perms).unwrap();
    }

    let (resp, ev) = voice_start(&dir, false, &[json!({ "modelId": "ggml-tiny.en.bin" })]);
    assert_eq!(resp["ok"], false);
    assert_eq!(resp["error"], NO_WAV_AUDIO_ERROR);
    assert_eq!(resp["state"]["enabled"], false);
    assert_eq!(resp["state"]["capturing"], false);
    assert!(ev.is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pinned_model_sha256_table_covers_allowlist_and_rejects_tampering() {
    for model in ALLOWED_VOICE_MODELS {
        let digest = pinned_model_sha256(model).expect("every allowed model must be pinned");
        assert_eq!(digest.len(), 64);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
    }
    assert!(verify_model_sha256("ggml-tiny.en.bin", b"tampered-bytes").is_err());
    assert!(verify_model_sha256("unpinned-model.bin", b"anything").is_err());
}

#[test]
fn streaming_model_download_verifies_sha256_and_cleans_up_tmp_on_failure() {
    use sha2::{Digest, Sha256};

    let dir = temp_test_dir("stream-model");
    let models_dir = dir.join(VOICE_MODELS_DIR);
    let dst = models_dir.join("ggml-tiny.en.bin");
    let payload = b"streaming-whisper-model-payload-test-bytes";
    let digest = Sha256::digest(payload);
    let mut expected_hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(expected_hex, "{b:02x}");
    }

    // Bad digest fails, never creates target file, and leaves zero .tmp files behind.
    let bad = stream_and_verify_model_to_path(
        payload.as_slice(),
        "ggml-tiny.en.bin",
        &"0".repeat(64),
        &dst,
        1024,
    );
    assert!(bad.is_err());
    assert!(!dst.exists());
    assert_eq!(fs::read_dir(&models_dir).unwrap().count(), 0);

    // Size cap violation fails and cleans up .tmp file.
    let too_big = stream_and_verify_model_to_path(
        payload.as_slice(),
        "ggml-tiny.en.bin",
        &expected_hex,
        &dst,
        8,
    );
    assert!(too_big.is_err());
    assert!(!dst.exists());
    assert_eq!(fs::read_dir(&models_dir).unwrap().count(), 0);

    // Empty stream fails and cleans up .tmp file.
    let empty = stream_and_verify_model_to_path(
        b"".as_slice(),
        "ggml-tiny.en.bin",
        &expected_hex,
        &dst,
        1024,
    );
    assert!(empty.is_err());
    assert!(!dst.exists());
    assert_eq!(fs::read_dir(&models_dir).unwrap().count(), 0);

    // Valid digest atomically renames .tmp -> destination with zero leftover .tmp files.
    stream_and_verify_model_to_path(
        payload.as_slice(),
        "ggml-tiny.en.bin",
        &expected_hex,
        &dst,
        1024,
    )
    .expect("matching digest must succeed");
    assert_eq!(fs::read(&dst).unwrap(), payload);
    assert_eq!(fs::read_dir(&models_dir).unwrap().count(), 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn model_download_agent_fails_closed_on_invalid_proxy_url() {
    assert!(build_model_download_agent_with_proxy(Some("")).is_err());
    assert!(build_model_download_agent_with_proxy(Some("   ")).is_err());
    assert!(build_model_download_agent_with_proxy(Some("://not a valid proxy")).is_err());
    assert!(build_model_download_agent_with_proxy(Some("http://127.0.0.1:8080")).is_ok());
    assert!(build_model_download_agent_with_proxy(None).is_ok());
}

#[test]
fn find_whisper_binary_ignores_unverified_path_and_requires_voice_models_dir() {
    let dir = temp_test_dir("bin-scope");
    assert!(find_whisper_binary(&dir).is_none());

    let models_dir = dir.join(VOICE_MODELS_DIR);
    fs::create_dir_all(&models_dir).unwrap();
    let bin_name = if cfg!(windows) {
        "whisper-cli.exe"
    } else {
        "whisper-cli"
    };
    let bin_path = models_dir.join(bin_name);
    fs::write(&bin_path, b"stub").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&bin_path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin_path, perms).unwrap();
    }
    assert_eq!(find_whisper_binary(&dir), Some(bin_path));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stop_capture_clears_last_transcript_and_verify_only_rejects_tampered_model() {
    let _test_guard = VOICE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_test_dir("stop-and-tamper");
    with_controller(|ctrl| {
        ctrl.enabled = true;
        ctrl.capturing = true;
        ctrl.last_transcript = Some("sensitive dictated text".to_string());
    });
    let stopped = voice_stop(&dir);
    assert!(stopped["state"]["lastTranscript"].is_null());

    let models_dir = dir.join(VOICE_MODELS_DIR);
    fs::create_dir_all(&models_dir).unwrap();
    fs::write(models_dir.join("ggml-tiny.en.bin"), b"tampered").unwrap();
    let verify = voice_model_download(
        &dir,
        false,
        &[json!({ "modelId": "ggml-tiny.en.bin", "verifyOnly": true })],
    );
    assert_eq!(verify["ok"], false);
    assert_eq!(verify["installed"], false);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pure_mode_hides_model_path_and_stream_cancel_removes_tmp() {
    let dir = std::env::temp_dir().join(format!("aether-voice-pure-{}", uuid::Uuid::new_v4()));
    let models_dir = dir.join(VOICE_MODELS_DIR);
    fs::create_dir_all(&models_dir).unwrap();
    fs::write(models_dir.join("ggml-tiny.en.bin"), b"dummy-model").unwrap();

    let status_pure = voice_status(&dir, true);
    assert_eq!(status_pure["state"]["enabled"], false);
    assert_eq!(status_pure["state"]["modelPath"], serde_json::Value::Null);

    let dst = models_dir.join("cancel-test.bin");
    let err = super::model_download::stream_and_verify_model_to_path_cancellable(
        std::io::Cursor::new(b"partial-bytes"),
        "ggml-tiny.en.bin",
        "00",
        &dst,
        1024,
        || true,
    )
    .unwrap_err();
    assert!(err.to_lowercase().contains("cancel"));
    assert!(!dst.exists());
    let leftover_tmps = fs::read_dir(&models_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .count();
    assert_eq!(leftover_tmps, 0);

    let _ = fs::remove_dir_all(&dir);
}
