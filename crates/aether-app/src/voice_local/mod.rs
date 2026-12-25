//! Opt-in strictly local Whisper voice transcription backend (default-off).
//!
//! Privacy invariants:
//! - Default posture is `enabled: false`, `capturing: false`, `local_only: true`.
//! - Audio payloads (`audioWavBase64`) are decoded into `ZeroedBytes` (hard-capped at 10 MiB),
//!   validated as `RIFF....WAVE`, passed exclusively to a local Whisper binary, deleted from
//!   temp storage immediately (even on error/panic), and explicitly zeroed on drop.
//! - Audio bytes are NEVER transmitted over any HTTP/network client.
//! - Model downloads occur ONLY on explicit `voice_model_download` calls (when not `verifyOnly`
//!   and not already installed) from the pinned `huggingface.co/ggerganov/whisper.cpp` URL with
//!   a 512 MiB hard cap, and are hard-blocked in Pure mode.

mod model_download;
#[cfg(test)]
mod tests;

#[cfg(test)]
use model_download::{
    build_model_download_agent_with_proxy, is_allowed_model_download_url,
    stream_and_verify_model_to_path, verify_model_sha256,
};
use model_download::{
    download_pinned_model_to_path_cancellable, optional_pinned_whisper_binary_sha256,
    pinned_model_sha256, verify_regular_file_sha256,
};

use aether_core::storage::harden_sensitive_file;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{compiler_fence, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub(crate) const ALLOWED_VOICE_MODELS: &[&str] = &[
    "ggml-tiny.bin",
    "ggml-tiny.en.bin",
    "ggml-base.bin",
    "ggml-base.en.bin",
    "ggml-small.bin",
    "ggml-small.en.bin",
];

pub(crate) const DEFAULT_VOICE_MODEL_ID: &str = "ggml-base.en.bin";
const VOICE_MODELS_DIR: &str = "voice-models";
const MAX_AUDIO_WAV_BYTES: usize = 10 * 1024 * 1024;
pub(super) const MAX_VOICE_MODEL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_WHISPER_STDOUT_BYTES: usize = 256 * 1024;
const MAX_WHISPER_STDERR_BYTES: usize = 64 * 1024;
const MAX_TRANSCRIPT_CHARS: usize = 16_000;
const WHISPER_TIMEOUT: Duration = Duration::from_secs(120);
const WHISPER_POLL_INTERVAL: Duration = Duration::from_millis(20);
pub(super) const MAX_DOWNLOAD_REDIRECTS: usize = 5;
pub(super) const PINNED_MODEL_URL_PREFIX: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";
const MISSING_VOICE_ASSETS_ERROR: &str =
    "Local Whisper model or binary not installed yet. Download a local model in AI Settings (strictly offline; zero cloud audio upload).";
const NO_WAV_AUDIO_ERROR: &str =
    "No WAV audio payload supplied; attach or record a WAV clip to transcribe.";
const PURE_MODE_VOICE_ERROR: &str = "Local voice transcription is disabled in Pure mode";

/// Pinned SHA-256 checksums for official `ggerganov/whisper.cpp` GGML binaries on Hugging Face.
pub(super) const PINNED_MODEL_SHA256: &[(&str, &str)] = &[
    (
        "ggml-tiny.bin",
        "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21",
    ),
    (
        "ggml-tiny.en.bin",
        "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f",
    ),
    (
        "ggml-base.bin",
        "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    ),
    (
        "ggml-base.en.bin",
        "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
    ),
    (
        "ggml-small.bin",
        "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
    ),
    (
        "ggml-small.en.bin",
        "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
    ),
];

const WHISPER_BINARY_CANDIDATES: &[&str] =
    &["whisper-cli.exe", "whisper-cli", "whisper.exe", "whisper"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VoiceSessionState {
    pub enabled: bool,
    pub model_id: String,
    pub capturing: bool,
    pub local_only: bool,
    pub model_installed: bool,
    pub binary_available: bool,
    pub model_path: Option<String>,
    pub last_transcript: Option<String>,
    pub error: Option<String>,
}

impl Default for VoiceSessionState {
    fn default() -> Self {
        Self {
            enabled: false,
            model_id: DEFAULT_VOICE_MODEL_ID.to_string(),
            capturing: false,
            local_only: true,
            model_installed: false,
            binary_available: false,
            model_path: None,
            last_transcript: None,
            error: None,
        }
    }
}

/// Heap byte buffer that explicitly zeroes its contents before release.
pub(super) struct ZeroedBytes(Vec<u8>);

impl ZeroedBytes {
    fn with_capacity(cap: usize) -> Self {
        Self(Vec::with_capacity(cap))
    }

    fn as_slice(&self) -> &[u8] {
        &self.0
    }

    fn zero_and_clear(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
        self.0.clear();
        compiler_fence(Ordering::SeqCst);
    }
}

impl Drop for ZeroedBytes {
    fn drop(&mut self) {
        self.zero_and_clear();
    }
}

/// Deletes the temporary WAV file immediately on drop (even on error, cancel, or panic).
pub(super) struct TempWavGuard {
    path: PathBuf,
}

impl TempWavGuard {
    fn create(bytes: &[u8]) -> Result<Self, String> {
        let dir = std::env::temp_dir();
        let file_name = format!("aether-voice-{}.wav", Uuid::new_v4().simple());
        let path = dir.join(file_name);
        let write_res = (|| -> std::io::Result<()> {
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(&path)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&path);
            return Err(format!("Failed to write temporary local WAV file: {err}"));
        }
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWavGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(super) fn zero_string(s: &mut String) {
    zeroize::Zeroize::zeroize(s);
    compiler_fence(Ordering::SeqCst);
}

pub(super) struct VoiceController {
    enabled: bool,
    model_id: &'static str,
    capturing: bool,
    posture_gen: u64,
    next_run_id: u64,
    active_run_id: Option<u64>,
    last_transcript: Option<String>,
    error: Option<String>,
    active_child: Option<Child>,
    audio_buffer: Option<ZeroedBytes>,
}

impl VoiceController {
    const fn default_idle() -> Self {
        Self {
            enabled: false,
            model_id: DEFAULT_VOICE_MODEL_ID,
            capturing: false,
            posture_gen: 0,
            next_run_id: 1,
            active_run_id: None,
            last_transcript: None,
            error: None,
            active_child: None,
            audio_buffer: None,
        }
    }

    fn kill_active_child(&mut self) {
        if let Some(mut child) = self.active_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn zero_audio_buffer(&mut self) {
        if let Some(mut buf) = self.audio_buffer.take() {
            buf.zero_and_clear();
        }
    }

    fn clear_transcript(&mut self) {
        if let Some(mut tx) = self.last_transcript.take() {
            zero_string(&mut tx);
        }
    }

    fn shutdown_for_pure(&mut self) {
        self.posture_gen = self.posture_gen.wrapping_add(1);
        self.active_run_id = None;
        self.kill_active_child();
        self.zero_audio_buffer();
        self.clear_transcript();
        self.enabled = false;
        self.capturing = false;
        self.error = None;
    }

    fn stop_capture(&mut self) {
        self.posture_gen = self.posture_gen.wrapping_add(1);
        self.active_run_id = None;
        self.kill_active_child();
        self.zero_audio_buffer();
        self.clear_transcript();
        self.enabled = false;
        self.capturing = false;
    }

    fn snapshot(&self, data_dir: &Path, is_pure: bool) -> VoiceSessionState {
        let model_path_buf = model_path_for(data_dir, self.model_id);
        let model_installed = fs::symlink_metadata(&model_path_buf)
            .map(|m| !m.file_type().is_symlink() && m.is_file())
            .unwrap_or(false);
        let binary_available = find_whisper_binary(data_dir).is_some();
        let model_path = model_installed.then(|| model_path_buf.to_string_lossy().into_owned());
        if is_pure {
            return VoiceSessionState {
                enabled: false,
                model_id: self.model_id.to_string(),
                capturing: false,
                local_only: true,
                model_installed,
                binary_available,
                model_path: None,
                last_transcript: None,
                error: None,
            };
        }
        VoiceSessionState {
            enabled: self.enabled,
            model_id: self.model_id.to_string(),
            capturing: self.capturing,
            local_only: true,
            model_installed,
            binary_available,
            model_path,
            last_transcript: self.last_transcript.clone(),
            error: self.error.clone(),
        }
    }
}

static VOICE_CONTROLLER: LazyLock<Mutex<VoiceController>> =
    LazyLock::new(|| Mutex::new(VoiceController::default_idle()));

pub(super) fn with_controller<R>(f: impl FnOnce(&mut VoiceController) -> R) -> R {
    let mut guard = VOICE_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

pub(super) fn validate_voice_model_id(raw: &str) -> Result<&'static str, String> {
    if raw.contains("..") || raw.contains('/') || raw.contains('\\') || raw.contains('\0') {
        return Err(format!("Invalid local Whisper model ID: '{raw}'"));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Local Whisper model ID cannot be empty".to_string());
    }
    ALLOWED_VOICE_MODELS
        .iter()
        .copied()
        .find(|allowed| *allowed == trimmed)
        .ok_or_else(|| format!("Unsupported local Whisper model ID: '{trimmed}'"))
}

pub(super) fn model_path_for(data_dir: &Path, model_id: &str) -> PathBuf {
    data_dir.join(VOICE_MODELS_DIR).join(model_id)
}

pub(super) fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

pub(super) fn find_whisper_binary(data_dir: &Path) -> Option<PathBuf> {
    // Strictly restrict Whisper binary lookup to `<data_dir>/voice-models` (never search
    // unverified `PATH` directories or follow symlinks outside the managed directory).
    let local_dir = data_dir.join(VOICE_MODELS_DIR);
    for candidate in WHISPER_BINARY_CANDIDATES {
        let local_bin = local_dir.join(candidate);
        let is_non_symlink = fs::symlink_metadata(&local_bin)
            .map(|m| !m.file_type().is_symlink())
            .unwrap_or(false);
        if is_non_symlink && is_executable_file(&local_bin) {
            return Some(local_bin);
        }
    }
    None
}

pub(super) fn validate_wav_header(bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("Audio WAV payload is empty".to_string());
    }
    if bytes.len() > MAX_AUDIO_WAV_BYTES {
        return Err(format!(
            "Audio WAV payload exceeds the {} MiB limit",
            MAX_AUDIO_WAV_BYTES / (1024 * 1024)
        ));
    }
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Audio payload must be a valid RIFF/WAVE file".to_string());
    }
    Ok(())
}

pub(super) fn decode_wav_base64_zeroed(raw_b64: &str) -> Result<ZeroedBytes, String> {
    let max_b64_len = MAX_AUDIO_WAV_BYTES.div_ceil(3) * 4;
    let mut clean_b64 = String::with_capacity(raw_b64.len().min(max_b64_len));
    for ch in raw_b64.chars() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        if clean_b64.len() >= max_b64_len {
            zero_string(&mut clean_b64);
            return Err(format!(
                "Audio WAV payload exceeds the {} MiB limit",
                MAX_AUDIO_WAV_BYTES / (1024 * 1024)
            ));
        }
        clean_b64.push(ch);
    }
    if clean_b64.is_empty() {
        return Err("Audio WAV base64 payload is empty".to_string());
    }
    let estimated = (clean_b64.len() / 4)
        .saturating_mul(3)
        .min(MAX_AUDIO_WAV_BYTES);
    let mut decoded = ZeroedBytes::with_capacity(estimated);
    let decode_res =
        base64::engine::general_purpose::STANDARD.decode_vec(&clean_b64, &mut decoded.0);
    zero_string(&mut clean_b64);
    if let Err(err) = decode_res {
        return Err(format!("Invalid audio WAV base64 payload: {err}"));
    }
    validate_wav_header(decoded.as_slice())?;
    Ok(decoded)
}

fn read_capped<R: Read>(mut reader: R, cap: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = reader.by_ref().take(cap as u64).read_to_end(&mut out);
    out
}

pub(super) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(super) fn extract_model_id_arg(
    args: &[Value],
    fallback: &'static str,
) -> Result<&'static str, String> {
    let raw = args
        .first()
        .and_then(|v| v.get("modelId"))
        .and_then(|v| v.as_str());
    match raw {
        Some(id) => validate_voice_model_id(id),
        None => Ok(fallback),
    }
}

pub(super) fn run_local_whisper(
    binary_path: &Path,
    model_path: &Path,
    wav_bytes: &ZeroedBytes,
    model_id: &'static str,
    expected_gen: u64,
    spawned_run_id: &mut Option<u64>,
) -> Result<String, String> {
    let temp_wav = TempWavGuard::create(wav_bytes.as_slice())?;
    let mut cmd = Command::new(binary_path);
    cmd.arg("-m")
        .arg(model_path)
        .arg("-f")
        .arg(temp_wav.path())
        .arg("--no-timestamps")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    // Hold VOICE_CONTROLLER lock across the posture_gen check and child spawn so a concurrent
    // `shutdown_voice_on_pure()` or `voice_stop()` can never miss the spawned process.
    let (run_id, stdout, stderr) = with_controller(|ctrl| -> Result<_, String> {
        if ctrl.posture_gen != expected_gen {
            return Err("Local Whisper transcription cancelled before spawn".to_string());
        }
        let is_bin_regular = fs::symlink_metadata(binary_path)
            .map(|m| !m.file_type().is_symlink() && m.is_file())
            .unwrap_or(false);
        if !is_bin_regular {
            return Err("Refusing symlink or missing Whisper binary".to_string());
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start local Whisper binary: {e}"))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        ctrl.kill_active_child();
        let run_id = ctrl.next_run_id;
        ctrl.next_run_id = ctrl.next_run_id.wrapping_add(1).max(1);
        ctrl.active_run_id = Some(run_id);
        ctrl.model_id = model_id;
        ctrl.enabled = true;
        ctrl.capturing = true;
        ctrl.error = None;
        ctrl.active_child = Some(child);
        *spawned_run_id = Some(run_id);
        Ok((run_id, stdout, stderr))
    })?;
    let stdout_handle =
        stdout.map(|s| std::thread::spawn(move || read_capped(s, MAX_WHISPER_STDOUT_BYTES)));
    let stderr_handle =
        stderr.map(|s| std::thread::spawn(move || read_capped(s, MAX_WHISPER_STDERR_BYTES)));

    let deadline = Instant::now() + WHISPER_TIMEOUT;
    let exit_status = loop {
        let state = with_controller(|ctrl| {
            if ctrl.active_run_id != Some(run_id) || ctrl.posture_gen != expected_gen {
                return Err("Local Whisper transcription cancelled".to_string());
            }
            let Some(proc) = ctrl.active_child.as_mut() else {
                return Err("Local Whisper transcription cancelled".to_string());
            };
            match proc.try_wait() {
                Ok(Some(status)) => {
                    ctrl.active_child = None;
                    Ok(Some(status))
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let msg = "Local Whisper transcription timed out".to_string();
                        ctrl.kill_active_child();
                        ctrl.zero_audio_buffer();
                        ctrl.active_run_id = None;
                        ctrl.enabled = false;
                        ctrl.capturing = false;
                        if ctrl.posture_gen == expected_gen {
                            ctrl.error = Some(msg.clone());
                        }
                        return Err(msg);
                    }
                    Ok(None)
                }
                Err(err) => {
                    let msg = format!("Failed while waiting on local Whisper: {err}");
                    ctrl.kill_active_child();
                    ctrl.zero_audio_buffer();
                    ctrl.active_run_id = None;
                    ctrl.enabled = false;
                    ctrl.capturing = false;
                    if ctrl.posture_gen == expected_gen {
                        ctrl.error = Some(msg.clone());
                    }
                    Err(msg)
                }
            }
        });
        match state {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(WHISPER_POLL_INTERVAL),
            Err(err) => {
                drop(temp_wav);
                let _ = stdout_handle.map(|h| h.join());
                let _ = stderr_handle.map(|h| h.join());
                return Err(err);
            }
        }
    };

    drop(temp_wav);
    let mut stdout_bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let mut stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if !exit_status.success() {
        let err_snippet = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
        zeroize::Zeroize::zeroize(&mut stdout_bytes);
        zeroize::Zeroize::zeroize(&mut stderr_bytes);
        compiler_fence(Ordering::SeqCst);
        let err_msg = if err_snippet.is_empty() {
            format!("Local Whisper exited with status {exit_status}")
        } else {
            format!("Local Whisper failed: {err_snippet}")
        };
        with_controller(|ctrl| {
            if ctrl.active_run_id == Some(run_id) {
                ctrl.zero_audio_buffer();
                ctrl.active_run_id = None;
                ctrl.enabled = false;
                ctrl.capturing = false;
                if ctrl.posture_gen == expected_gen {
                    ctrl.error = Some(err_msg.clone());
                }
            }
        });
        return Err(err_msg);
    }

    let raw_text = String::from_utf8_lossy(&stdout_bytes);
    let cleaned: String = raw_text.trim().chars().take(MAX_TRANSCRIPT_CHARS).collect();
    zeroize::Zeroize::zeroize(&mut stdout_bytes);
    zeroize::Zeroize::zeroize(&mut stderr_bytes);
    compiler_fence(Ordering::SeqCst);
    Ok(cleaned)
}

fn finalize_voice_success(
    ctrl: &mut VoiceController,
    data_dir: &Path,
    spawned_run_id: Option<u64>,
    expected_gen: u64,
    text: &str,
) -> (bool, VoiceSessionState) {
    let owns_run = spawned_run_id.is_some_and(|run_id| ctrl.active_run_id == Some(run_id));
    if owns_run && ctrl.enabled && ctrl.posture_gen == expected_gen {
        ctrl.active_run_id = None;
        ctrl.capturing = false;
        ctrl.last_transcript = Some(text.to_string());
        ctrl.error = None;
        (true, ctrl.snapshot(data_dir, false))
    } else {
        if owns_run {
            ctrl.active_run_id = None;
        }
        (false, ctrl.snapshot(data_dir, false))
    }
}

/// Immediately kills any running local Whisper child process, zeroes and drops audio buffers,
/// clears any retained transcript, and resets voice state to idle/default-off.
pub(crate) fn shutdown_voice_on_pure() {
    with_controller(|ctrl| ctrl.shutdown_for_pure());
}

/// Returns `{ ok: true, state }`. Guarantees `enabled: false, capturing: false, localOnly: true`
/// in Pure mode.
pub(crate) fn voice_status(data_dir: &Path, is_pure: bool) -> Value {
    let state = with_controller(|ctrl| {
        if is_pure {
            ctrl.shutdown_for_pure();
        }
        ctrl.snapshot(data_dir, is_pure)
    });
    json!({ "ok": true, "state": state })
}

/// Starts local voice capture or transcribes an optional inline `audioWavBase64` buffer locally.
/// Returns `(ipc_payload, optional_voice_transcript_event_payload)`.
pub(crate) fn voice_start(
    data_dir: &Path,
    is_pure: bool,
    args: &[Value],
) -> (Value, Option<Value>) {
    if is_pure {
        let state = with_controller(|ctrl| {
            ctrl.shutdown_for_pure();
            ctrl.snapshot(data_dir, true)
        });
        return (
            json!({
                "ok": false,
                "error": PURE_MODE_VOICE_ERROR,
                "state": state,
            }),
            None,
        );
    }

    let fallback_model = with_controller(|ctrl| ctrl.model_id);
    let model_id = match extract_model_id_arg(args, fallback_model) {
        Ok(id) => id,
        Err(err) => {
            let state = with_controller(|ctrl| {
                ctrl.enabled = false;
                ctrl.capturing = false;
                ctrl.error = Some(err.clone());
                ctrl.snapshot(data_dir, false)
            });
            return (json!({ "ok": false, "error": err, "state": state }), None);
        }
    };

    let model_path = model_path_for(data_dir, model_id);
    let model_is_regular = fs::symlink_metadata(&model_path)
        .map(|m| !m.file_type().is_symlink() && m.is_file())
        .unwrap_or(false);
    let Some(binary_path) = find_whisper_binary(data_dir).filter(|_| model_is_regular) else {
        let state = with_controller(|ctrl| {
            ctrl.model_id = model_id;
            ctrl.enabled = false;
            ctrl.capturing = false;
            ctrl.error = Some(MISSING_VOICE_ASSETS_ERROR.to_string());
            ctrl.snapshot(data_dir, false)
        });
        return (
            json!({
                "ok": false,
                "error": MISSING_VOICE_ASSETS_ERROR,
                "state": state,
            }),
            None,
        );
    };

    let audio_b64 = args
        .first()
        .and_then(|v| v.get("audioWavBase64"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let Some(raw_b64) = audio_b64 else {
        let state = with_controller(|ctrl| {
            ctrl.model_id = model_id;
            ctrl.enabled = false;
            ctrl.capturing = false;
            ctrl.error = Some(NO_WAV_AUDIO_ERROR.to_string());
            ctrl.snapshot(data_dir, false)
        });
        return (
            json!({
                "ok": false,
                "error": NO_WAV_AUDIO_ERROR,
                "state": state,
            }),
            None,
        );
    };

    let mut wav_bytes = match decode_wav_base64_zeroed(raw_b64) {
        Ok(bytes) => bytes,
        Err(err) => {
            let state = with_controller(|ctrl| {
                ctrl.model_id = model_id;
                ctrl.enabled = false;
                ctrl.capturing = false;
                ctrl.error = Some(err.clone());
                ctrl.snapshot(data_dir, false)
            });
            return (json!({ "ok": false, "error": err, "state": state }), None);
        }
    };

    let Some(expected_model_sha) = pinned_model_sha256(model_id) else {
        let err = format!("No pinned SHA-256 digest registered for Whisper model '{model_id}'");
        let state = with_controller(|ctrl| {
            ctrl.enabled = false;
            ctrl.capturing = false;
            ctrl.error = Some(err.clone());
            ctrl.snapshot(data_dir, false)
        });
        return (json!({ "ok": false, "error": err, "state": state }), None);
    };
    if let Err(err) = verify_regular_file_sha256(&model_path, expected_model_sha, model_id) {
        let state = with_controller(|ctrl| {
            ctrl.enabled = false;
            ctrl.capturing = false;
            ctrl.error = Some(err.clone());
            ctrl.snapshot(data_dir, false)
        });
        return (json!({ "ok": false, "error": err, "state": state }), None);
    }
    if let Some(expected_bin_sha) = optional_pinned_whisper_binary_sha256() {
        if let Err(err) = verify_regular_file_sha256(&binary_path, expected_bin_sha, "whisper-cli")
        {
            let state = with_controller(|ctrl| {
                ctrl.enabled = false;
                ctrl.capturing = false;
                ctrl.error = Some(err.clone());
                ctrl.snapshot(data_dir, false)
            });
            return (json!({ "ok": false, "error": err, "state": state }), None);
        }
    }

    let expected_gen = with_controller(|ctrl| ctrl.posture_gen);
    let mut spawned_run_id = None;
    let result = run_local_whisper(
        &binary_path,
        &model_path,
        &wav_bytes,
        model_id,
        expected_gen,
        &mut spawned_run_id,
    );
    wav_bytes.zero_and_clear();
    drop(wav_bytes);

    match result {
        Ok(text) => {
            let (committed, state) = with_controller(|ctrl| {
                finalize_voice_success(ctrl, data_dir, spawned_run_id, expected_gen, &text)
            });
            if !committed {
                return (
                    json!({
                        "ok": false,
                        "error": "Local Whisper transcription cancelled",
                        "state": state,
                    }),
                    None,
                );
            }
            let event_payload = json!({
                "text": text,
                "final": true,
                "modelId": model_id,
                "localOnly": true,
                "timestampUnix": now_unix_secs(),
            });
            (json!({ "ok": true, "state": state }), Some(event_payload))
        }
        Err(err) => {
            let state = with_controller(|ctrl| {
                let owns_state = match spawned_run_id {
                    Some(run_id) => ctrl.active_run_id == Some(run_id),
                    None => ctrl.active_run_id.is_none() && ctrl.posture_gen == expected_gen,
                };
                if owns_state {
                    ctrl.zero_audio_buffer();
                    ctrl.active_run_id = None;
                    ctrl.enabled = false;
                    ctrl.capturing = false;
                    if ctrl.posture_gen == expected_gen {
                        ctrl.error = Some(err.clone());
                    }
                }
                ctrl.snapshot(data_dir, false)
            });
            (json!({ "ok": false, "error": err, "state": state }), None)
        }
    }
}

/// Stops local capture, kills any running Whisper process, and zeroes audio buffers.
pub(crate) fn voice_stop(data_dir: &Path) -> Value {
    let state = with_controller(|ctrl| {
        ctrl.stop_capture();
        ctrl.snapshot(data_dir, false)
    });
    json!({ "ok": true, "state": state })
}

/// Verifies or explicitly downloads an allowlisted local Whisper GGML model from the pinned
/// HuggingFace URL (512 MiB hard cap). Hard-blocked in Pure mode.
pub(crate) fn voice_model_download(data_dir: &Path, is_pure: bool, args: &[Value]) -> Value {
    if is_pure {
        let state = with_controller(|ctrl| {
            ctrl.shutdown_for_pure();
            ctrl.snapshot(data_dir, true)
        });
        return json!({
            "ok": false,
            "installed": false,
            "error": PURE_MODE_VOICE_ERROR,
            "state": state,
        });
    }

    let fallback_model = with_controller(|ctrl| ctrl.model_id);
    let model_id = match extract_model_id_arg(args, fallback_model) {
        Ok(id) => id,
        Err(err) => {
            let state = with_controller(|ctrl| {
                ctrl.error = Some(err.clone());
                ctrl.snapshot(data_dir, false)
            });
            return json!({
                "ok": false,
                "installed": false,
                "error": err,
                "state": state,
            });
        }
    };

    let verify_only = args
        .first()
        .and_then(|v| v.get("verifyOnly"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let model_path = model_path_for(data_dir, model_id);
    let exists_as_regular = fs::symlink_metadata(&model_path)
        .map(|m| !m.file_type().is_symlink() && m.is_file())
        .unwrap_or(false);
    let verify_res = if exists_as_regular {
        match pinned_model_sha256(model_id) {
            Some(expected_hex) => verify_regular_file_sha256(&model_path, expected_hex, model_id),
            None => Err(format!(
                "No pinned SHA-256 digest registered for Whisper model '{model_id}'"
            )),
        }
    } else if fs::symlink_metadata(&model_path).is_ok() {
        Err(format!(
            "Refusing symlink or non-regular Whisper model file: {}",
            model_path.display()
        ))
    } else {
        Ok(())
    };
    if let Err(err) = verify_res {
        let state = with_controller(|ctrl| {
            ctrl.model_id = model_id;
            ctrl.error = Some(err.clone());
            ctrl.snapshot(data_dir, false)
        });
        return json!({
            "ok": false,
            "installed": false,
            "error": err,
            "state": state,
        });
    }
    if exists_as_regular || verify_only {
        let state = with_controller(|ctrl| {
            ctrl.model_id = model_id;
            ctrl.error = None;
            ctrl.snapshot(data_dir, false)
        });
        return json!({
            "ok": true,
            "installed": exists_as_regular,
            "state": state,
        });
    }

    let expected_gen = with_controller(|ctrl| ctrl.posture_gen);
    if let Err(err) = download_pinned_model_to_path_cancellable(model_id, &model_path, || {
        with_controller(|ctrl| ctrl.posture_gen != expected_gen)
    }) {
        let message =
            format!("Offline or unable to download local Whisper model '{model_id}': {err}");
        let state = with_controller(|ctrl| {
            ctrl.model_id = model_id;
            ctrl.error = Some(message.clone());
            ctrl.snapshot(data_dir, false)
        });
        return json!({
            "ok": false,
            "installed": false,
            "error": message,
            "state": state,
        });
    }
    if let Err(err) = harden_sensitive_file(&model_path) {
        eprintln!(
            "[aether-voice] warning: could not harden ACL on {}: {err}",
            model_path.display()
        );
    }

    let state = with_controller(|ctrl| {
        ctrl.model_id = model_id;
        ctrl.error = None;
        ctrl.snapshot(data_dir, false)
    });
    json!({
        "ok": true,
        "installed": true,
        "state": state,
    })
}

#[cfg(test)]
mod ok_ownership_tests {
    use super::*;

    #[test]
    fn finalize_voice_success_requires_active_run_ownership_and_posture_gen() {
        let dir = std::env::temp_dir().join(format!("aether-voice-own-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        // 1. Stale run #1 finishing after run #2 started must not touch run #2 state.
        let mut ctrl = VoiceController::default_idle();
        ctrl.enabled = true;
        ctrl.capturing = true;
        ctrl.posture_gen = 5;
        ctrl.active_run_id = Some(2);
        ctrl.last_transcript = Some("run-2-transcript".to_string());
        ctrl.error = Some("run-2-note".to_string());
        let (committed, snap) =
            finalize_voice_success(&mut ctrl, &dir, Some(1), 5, "stale-run-1-transcript");
        assert!(!committed);
        assert_eq!(ctrl.active_run_id, Some(2));
        assert!(ctrl.capturing);
        assert_eq!(snap.last_transcript.as_deref(), Some("run-2-transcript"));
        assert_eq!(snap.error.as_deref(), Some("run-2-note"));

        // 2. Owning run with mismatched posture_gen clears active_run_id only and refuses commit.
        ctrl.active_run_id = Some(2);
        let (committed, snap) =
            finalize_voice_success(&mut ctrl, &dir, Some(2), 4, "stale-gen-transcript");
        assert!(!committed);
        assert_eq!(ctrl.active_run_id, None);
        assert!(ctrl.capturing);
        assert_eq!(snap.last_transcript.as_deref(), Some("run-2-transcript"));

        // 3. Owning run with matching posture_gen and enabled commits and clears active_run_id.
        ctrl.active_run_id = Some(3);
        let (committed, snap) =
            finalize_voice_success(&mut ctrl, &dir, Some(3), 5, "fresh-run-3-transcript");
        assert!(committed);
        assert_eq!(ctrl.active_run_id, None);
        assert!(!ctrl.capturing);
        assert_eq!(
            snap.last_transcript.as_deref(),
            Some("fresh-run-3-transcript")
        );
        assert!(snap.error.is_none());

        // 4. Owning run when disabled clears active_run_id without overwriting transcript.
        ctrl.enabled = false;
        ctrl.capturing = true;
        ctrl.active_run_id = Some(4);
        let (committed, snap) =
            finalize_voice_success(&mut ctrl, &dir, Some(4), 5, "disabled-run-4-transcript");
        assert!(!committed);
        assert_eq!(ctrl.active_run_id, None);
        assert!(ctrl.capturing);
        assert_eq!(
            snap.last_transcript.as_deref(),
            Some("fresh-run-3-transcript")
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
