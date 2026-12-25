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

use aether_core::storage::harden_sensitive_file;
use aether_core::sync::constant_time_eq;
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
const MAX_VOICE_MODEL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_WHISPER_STDOUT_BYTES: usize = 256 * 1024;
const MAX_WHISPER_STDERR_BYTES: usize = 64 * 1024;
const MAX_TRANSCRIPT_CHARS: usize = 16_000;
const WHISPER_TIMEOUT: Duration = Duration::from_secs(120);
const WHISPER_POLL_INTERVAL: Duration = Duration::from_millis(20);
const MAX_DOWNLOAD_REDIRECTS: usize = 5;
const PINNED_MODEL_URL_PREFIX: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";
const MISSING_VOICE_ASSETS_ERROR: &str =
    "Local Whisper model or binary not installed yet. Download a local model in AI Settings (strictly offline; zero cloud audio upload).";
const NO_WAV_AUDIO_ERROR: &str =
    "No WAV audio payload supplied; attach or record a WAV clip to transcribe.";
const PURE_MODE_VOICE_ERROR: &str = "Local voice transcription is disabled in Pure mode";

/// Pinned SHA-256 checksums for official `ggerganov/whisper.cpp` GGML binaries on Hugging Face.
const PINNED_MODEL_SHA256: &[(&str, &str)] = &[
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

fn pinned_model_sha256(model_id: &str) -> Option<&'static str> {
    PINNED_MODEL_SHA256
        .iter()
        .find(|(id, _)| *id == model_id)
        .map(|(_, digest)| *digest)
}

/// Verifies that `path` is a regular non-symlink file whose streaming SHA-256 matches
/// `expected_sha256_hex` in constant time.
fn verify_regular_file_sha256(
    path: &Path,
    expected_sha256_hex: &str,
    label: &str,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Failed inspecting {label} '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!(
            "Refusing symlink or non-regular file for {label}: {}",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(0x0002_0000); // O_NOFOLLOW on Linux; best-effort symlink defense
    }
    let mut file = opts
        .open(path)
        .map_err(|e| format!("Failed opening {label} '{}': {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed reading {label} '{}': {e}", path.display()))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_VOICE_MODEL_BYTES {
            return Err(format!("{label} exceeds maximum permitted size"));
        }
        hasher.update(&buf[..n]);
    }
    if total == 0 {
        return Err(format!("{label} file is empty"));
    }
    let digest = hasher.finalize();
    let mut actual_hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(actual_hex, "{b:02x}");
    }
    let expected_lower = expected_sha256_hex.trim().to_ascii_lowercase();
    if !constant_time_eq(actual_hex.as_bytes(), expected_lower.as_bytes()) {
        return Err(format!(
            "SHA-256 verification failed for {label}: expected {expected_lower}, got {actual_hex}"
        ));
    }
    Ok(())
}

/// Optional build-time pinned SHA-256 digest for bundled `whisper-cli`.
fn optional_pinned_whisper_binary_sha256() -> Option<&'static str> {
    option_env!("AETHER_WHISPER_CLI_SHA256").filter(|s| s.trim().len() == 64)
}

#[cfg(test)]
fn verify_model_sha256(model_id: &str, bytes: &[u8]) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let Some(expected_hex) = pinned_model_sha256(model_id) else {
        return Err(format!(
            "No pinned SHA-256 digest registered for Whisper model '{model_id}'"
        ));
    };
    let digest = Sha256::digest(bytes);
    let mut actual_hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(actual_hex, "{b:02x}");
    }
    if !constant_time_eq(actual_hex.as_bytes(), expected_hex.as_bytes()) {
        return Err(format!(
            "SHA-256 verification failed for '{model_id}': expected {expected_hex}, got {actual_hex}"
        ));
    }
    Ok(())
}

/// Removes a staged `.tmp` model file on drop unless disarmed after atomic rename.
struct TempModelFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempModelFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempModelFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn replace_file_atomic(tmp_path: &Path, dst_path: &Path) -> Result<(), String> {
    aether_core::storage::replace_file_atomic(tmp_path, dst_path)
        .map_err(|e| format!("Atomic file replace failed: {e}"))
}

/// Streams a model response directly to a same-directory `.tmp` file in 64 KiB chunks while
/// incrementally computing SHA-256, enforcing `max_bytes`, and atomically renaming to
/// `model_path` ONLY after the pinned SHA-256 digest matches.
fn stream_and_verify_model_to_path<R: Read>(
    mut reader: R,
    model_id: &str,
    expected_sha256_hex: &str,
    model_path: &Path,
    max_bytes: u64,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    let parent = model_path
        .parent()
        .ok_or_else(|| "Model path has no parent directory".to_string())?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed creating local Whisper models directory: {e}"))?;

    let tmp_path = parent.join(format!(".{model_id}.{}.tmp", Uuid::new_v4().simple()));
    let mut tmp_guard = TempModelFileGuard::new(tmp_path.clone());

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&tmp_path)
        .map_err(|e| format!("Failed creating temporary model file: {e}"))?;

    let mut hasher = Sha256::new();
    let mut total_bytes: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Failed reading model stream: {e}"))?;
        if n == 0 {
            break;
        }
        total_bytes = total_bytes
            .checked_add(n as u64)
            .ok_or_else(|| "Model file size overflow".to_string())?;
        if total_bytes > max_bytes {
            return Err(format!(
                "Model file exceeds the {} MiB hard cap",
                MAX_VOICE_MODEL_BYTES / (1024 * 1024)
            ));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("Failed writing temporary model file: {e}"))?;
    }
    if total_bytes == 0 {
        return Err("Downloaded model file was empty".to_string());
    }
    file.sync_all()
        .map_err(|e| format!("Failed flushing temporary model file: {e}"))?;
    drop(file);

    let digest = hasher.finalize();
    let mut actual_hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(actual_hex, "{b:02x}");
    }
    let expected_lower = expected_sha256_hex.trim().to_ascii_lowercase();
    if !constant_time_eq(actual_hex.as_bytes(), expected_lower.as_bytes()) {
        return Err(format!(
            "SHA-256 verification failed for '{model_id}': expected {expected_lower}, got {actual_hex}"
        ));
    }

    replace_file_atomic(&tmp_path, model_path)?;
    tmp_guard.disarm();
    Ok(())
}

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
struct ZeroedBytes(Vec<u8>);

impl ZeroedBytes {
    fn with_capacity(cap: usize) -> Self {
        Self(Vec::with_capacity(cap))
    }

    fn as_slice(&self) -> &[u8] {
        &self.0
    }

    fn zero_and_clear(&mut self) {
        self.0.iter_mut().for_each(|b| *b = 0);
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
struct TempWavGuard {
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

fn zero_string(s: &mut String) {
    // SAFETY: Replacing valid UTF-8 bytes with ASCII `0x00` keeps the buffer valid UTF-8.
    unsafe {
        for b in s.as_bytes_mut() {
            *b = 0;
        }
    }
    s.clear();
    compiler_fence(Ordering::SeqCst);
}

struct VoiceController {
    enabled: bool,
    model_id: &'static str,
    capturing: bool,
    posture_gen: u64,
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
        self.kill_active_child();
        self.zero_audio_buffer();
        self.clear_transcript();
        self.enabled = false;
        self.capturing = false;
        self.error = None;
    }

    fn stop_capture(&mut self) {
        self.posture_gen = self.posture_gen.wrapping_add(1);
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
                model_path,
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

fn with_controller<R>(f: impl FnOnce(&mut VoiceController) -> R) -> R {
    let mut guard = VOICE_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

fn validate_voice_model_id(raw: &str) -> Result<&'static str, String> {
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

fn model_path_for(data_dir: &Path, model_id: &str) -> PathBuf {
    data_dir.join(VOICE_MODELS_DIR).join(model_id)
}

fn is_executable_file(path: &Path) -> bool {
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

fn find_whisper_binary(data_dir: &Path) -> Option<PathBuf> {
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

fn validate_wav_header(bytes: &[u8]) -> Result<(), String> {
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

fn decode_wav_base64_zeroed(raw_b64: &str) -> Result<ZeroedBytes, String> {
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

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn extract_model_id_arg(args: &[Value], fallback: &'static str) -> Result<&'static str, String> {
    let raw = args
        .first()
        .and_then(|v| v.get("modelId"))
        .and_then(|v| v.as_str());
    match raw {
        Some(id) => validate_voice_model_id(id),
        None => Ok(fallback),
    }
}

fn run_local_whisper(
    binary_path: &Path,
    model_path: &Path,
    wav_bytes: &ZeroedBytes,
    model_id: &'static str,
    expected_gen: u64,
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
    let (stdout, stderr) = with_controller(|ctrl| -> Result<_, String> {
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
        ctrl.model_id = model_id;
        ctrl.enabled = true;
        ctrl.capturing = true;
        ctrl.error = None;
        ctrl.active_child = Some(child);
        Ok((stdout, stderr))
    })?;
    let stdout_handle =
        stdout.map(|s| std::thread::spawn(move || read_capped(s, MAX_WHISPER_STDOUT_BYTES)));
    let stderr_handle =
        stderr.map(|s| std::thread::spawn(move || read_capped(s, MAX_WHISPER_STDERR_BYTES)));

    let deadline = Instant::now() + WHISPER_TIMEOUT;
    let exit_status = loop {
        let state = with_controller(|ctrl| {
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
                        ctrl.kill_active_child();
                        ctrl.capturing = false;
                        return Err("Local Whisper transcription timed out".to_string());
                    }
                    Ok(None)
                }
                Err(err) => {
                    ctrl.kill_active_child();
                    ctrl.capturing = false;
                    Err(format!("Failed while waiting on local Whisper: {err}"))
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
        stdout_bytes.iter_mut().for_each(|b| *b = 0);
        stderr_bytes.iter_mut().for_each(|b| *b = 0);
        compiler_fence(Ordering::SeqCst);
        return Err(if err_snippet.is_empty() {
            format!("Local Whisper exited with status {exit_status}")
        } else {
            format!("Local Whisper failed: {err_snippet}")
        });
    }

    let raw_text = String::from_utf8_lossy(&stdout_bytes);
    let cleaned: String = raw_text.trim().chars().take(MAX_TRANSCRIPT_CHARS).collect();
    stdout_bytes.iter_mut().for_each(|b| *b = 0);
    stderr_bytes.iter_mut().for_each(|b| *b = 0);
    compiler_fence(Ordering::SeqCst);
    Ok(cleaned)
}

fn is_allowed_model_download_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return false;
    }
    let Some(host) = parsed
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
    else {
        return false;
    };
    host == "huggingface.co" || host.ends_with(".huggingface.co") || host.ends_with(".hf.co")
}

fn build_model_download_agent_with_proxy(proxy_url: Option<&str>) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .redirects(0)
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(30))
        .timeout(Duration::from_secs(300));
    if let Some(raw_proxy) = proxy_url {
        let trimmed = raw_proxy.trim();
        if trimmed.is_empty() {
            return Err(
                "Configured proxy URL is empty; refusing direct clearnet download".to_string(),
            );
        }
        let proxy = ureq::Proxy::new(trimmed).map_err(|e| {
            format!("Invalid configured proxy URL; refusing direct clearnet fallback: {e}")
        })?;
        return Ok(builder.proxy(proxy).build());
    }
    builder = builder.resolver(crate::translator::SsrfSafePublicResolver);
    Ok(builder.build())
}

fn build_model_download_agent() -> Result<ureq::Agent, String> {
    let proxy_url = crate::translator::active_proxy_url();
    build_model_download_agent_with_proxy(proxy_url.as_deref())
}

fn download_pinned_model_to_path(model_id: &'static str, model_path: &Path) -> Result<(), String> {
    let Some(expected_sha256) = pinned_model_sha256(model_id) else {
        return Err(format!(
            "No pinned SHA-256 digest registered for Whisper model '{model_id}'"
        ));
    };
    let agent = build_model_download_agent()?;
    let initial_url = format!("{PINNED_MODEL_URL_PREFIX}{model_id}");
    let mut current_url =
        url::Url::parse(&initial_url).map_err(|e| format!("Invalid model URL: {e}"))?;
    if !is_allowed_model_download_url(current_url.as_str()) {
        return Err("Blocked untrusted Whisper model download URL".to_string());
    }

    let resp = (|| -> Result<ureq::Response, String> {
        for _hop in 0..=MAX_DOWNLOAD_REDIRECTS {
            let resp = agent
                .get(current_url.as_str())
                .set(
                    "User-Agent",
                    concat!(
                        "AetherBrowser/",
                        env!("CARGO_PKG_VERSION"),
                        " (LocalWhisper)"
                    ),
                )
                .set("Accept-Encoding", "identity")
                .call()
                .map_err(|e| format!("Download request failed: {e}"))?;
            if matches!(resp.status(), 301 | 302 | 303 | 307 | 308) {
                let loc = resp
                    .header("Location")
                    .ok_or_else(|| "Redirect missing Location header".to_string())?;
                let next_url = current_url
                    .join(loc)
                    .map_err(|e| format!("Invalid redirect URL: {e}"))?;
                if !is_allowed_model_download_url(next_url.as_str()) {
                    return Err(
                        "Blocked untrusted redirect host while downloading model".to_string()
                    );
                }
                current_url = next_url;
                continue;
            }
            if !(200..300).contains(&resp.status()) {
                return Err(format!("Unexpected HTTP status {}", resp.status()));
            }
            return Ok(resp);
        }
        Err("Too many redirects while downloading local Whisper model".to_string())
    })()?;

    if let Some(len_hdr) = resp.header("Content-Length") {
        if let Ok(len) = len_hdr.trim().parse::<u64>() {
            if len > MAX_VOICE_MODEL_BYTES {
                return Err(format!(
                    "Model file exceeds the {} MiB hard cap",
                    MAX_VOICE_MODEL_BYTES / (1024 * 1024)
                ));
            }
        }
    }

    stream_and_verify_model_to_path(
        resp.into_reader(),
        model_id,
        expected_sha256,
        model_path,
        MAX_VOICE_MODEL_BYTES,
    )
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
    let result = run_local_whisper(&binary_path, &model_path, &wav_bytes, model_id, expected_gen);
    wav_bytes.zero_and_clear();
    drop(wav_bytes);

    match result {
        Ok(text) => {
            let state = with_controller(|ctrl| {
                if ctrl.enabled && ctrl.posture_gen == expected_gen {
                    ctrl.capturing = false;
                    ctrl.last_transcript = Some(text.clone());
                    ctrl.error = None;
                }
                ctrl.snapshot(data_dir, false)
            });
            if !state.enabled {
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
                ctrl.zero_audio_buffer();
                ctrl.capturing = false;
                if ctrl.enabled {
                    ctrl.error = Some(err.clone());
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

    if let Err(err) = download_pinned_model_to_path(model_id, &model_path) {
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
mod tests {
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
}
