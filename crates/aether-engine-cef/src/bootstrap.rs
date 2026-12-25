//! CEF runtime auto-discovery, `archive.json` version validation,
//! SHA-256 verification, and Thin-Installer extraction orchestration.

use crate::cws::{extract_zip_bounded, validate_zip_entry_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Default expected CEF runtime version aligned with `Cargo.toml` (`cef = "158.1.1"`).
pub const DEFAULT_CEF_VERSION: &str = "158.1.1";

/// Maximum runtime archive file count and uncompressed byte budget (512 MB).
pub const MAX_RUNTIME_FILES: usize = 8_192;
pub const MAX_RUNTIME_UNCOMPRESSED_BYTES: usize = 512 * 1024 * 1024;

/// Errors returned by CEF runtime discovery, validation, and extraction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BootstrapError {
    /// No valid CEF runtime found in `CEF_PATH` or `%LOCALAPPDATA%\Aether\cef-runtime`.
    RuntimeNotFound { searched_paths: Vec<PathBuf> },
    /// `archive.json` is missing or malformed.
    InvalidArchiveManifest(String),
    /// Installed `archive.json` CEF version does not match the expected version.
    VersionMismatch { expected: String, actual: String },
    /// SHA-256 checksum verification failed.
    ChecksumMismatch { expected: String, actual: String },
    /// Required runtime binary or directory is missing.
    MissingRuntimeArtifact(String),
    /// Invalid artifact specification or unsafe path.
    InvalidSpec(String),
    /// Filesystem I/O or archive extraction failure.
    Io(String),
}

impl fmt::Display for BootstrapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RuntimeNotFound { searched_paths } => write!(
                f,
                "CEF runtime not found in searched locations: {:?}",
                searched_paths
            ),
            Self::InvalidArchiveManifest(msg) => write!(f, "invalid archive.json: {msg}"),
            Self::VersionMismatch { expected, actual } => write!(
                f,
                "CEF archive.json version mismatch: expected '{expected}', found '{actual}'"
            ),
            Self::ChecksumMismatch { expected, actual } => {
                write!(f, "SHA-256 mismatch: expected '{expected}', got '{actual}'")
            }
            Self::MissingRuntimeArtifact(msg) => write!(f, "missing CEF artifact: {msg}"),
            Self::InvalidSpec(msg) => write!(f, "invalid bootstrap spec: {msg}"),
            Self::Io(msg) => write!(f, "bootstrap I/O error: {msg}"),
        }
    }
}

impl std::error::Error for BootstrapError {}

/// Source location where the CEF runtime was discovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeDiscoverySource {
    /// Explicit `CEF_PATH` environment variable or override.
    CefPathEnv,
    /// Platform default (`%LOCALAPPDATA%\Aether\cef-runtime` on Windows).
    LocalAppData,
    /// Explicit Thin-Installer target directory.
    ThinInstallerTarget,
}

/// Parsed `archive.json` metadata supporting both `download-cef` and Aether runtime manifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveMetadata {
    /// Archive flavor (`"minimal"`, `"standard"`, etc.).
    #[serde(rename = "type", default = "default_archive_type")]
    pub file_type: String,
    /// Original archive filename (e.g. `"cef_binary_158.0.7+g..._windows64_minimal.tar.bz2"`).
    #[serde(default)]
    pub name: String,
    /// Optional upstream SHA-1 written by `download-cef`.
    #[serde(default)]
    pub sha1: Option<String>,
    /// Optional explicit CEF version (`"158.0.7"`). If omitted, parsed from `name`.
    #[serde(default)]
    pub cef_version: Option<String>,
    /// Optional Chromium version (`"158.0.7390.0"`).
    #[serde(default)]
    pub chromium_version: Option<String>,
    /// Optional SHA-256 digest of the runtime archive.
    #[serde(default)]
    pub sha256: Option<String>,
    /// Optional OS/arch tag (`"windows64"`, `"linux64"`, `"macosarm64"`).
    #[serde(default)]
    pub os_arch: Option<String>,
    /// Optional required relative files that must exist alongside `archive.json`.
    #[serde(default)]
    pub required_files: Vec<String>,
}

fn default_archive_type() -> String {
    "minimal".to_string()
}

impl ArchiveMetadata {
    /// Resolves the effective CEF version from `cef_version` or `name` (`cef_binary_<ver>+...`).
    pub fn resolved_cef_version(&self) -> Option<String> {
        if let Some(v) = self
            .cef_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(v.to_string());
        }
        extract_cef_version_from_archive_name(&self.name)
    }
}

/// Extracts `<major>.<minor>.<patch>` from `cef_binary_<ver>+...` archive filenames.
pub fn extract_cef_version_from_archive_name(name: &str) -> Option<String> {
    let rest = name.trim().strip_prefix("cef_binary_")?;
    let ver_part = rest.split(['+', '_']).next()?.trim();
    if ver_part.is_empty() || !ver_part.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    Some(ver_part.to_string())
}

/// Result of discovering and validating an installed CEF runtime directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CefRuntimeDiscovery {
    pub root_dir: PathBuf,
    pub source: RuntimeDiscoverySource,
    pub archive: ArchiveMetadata,
    pub resolved_cef_version: String,
}

/// Resolves the platform-specific Aether CEF runtime root (`%LOCALAPPDATA%\Aether\cef-runtime`).
pub fn default_cef_runtime_root(local_app_data_override: Option<&Path>) -> Option<PathBuf> {
    let base = if let Some(override_dir) = local_app_data_override {
        Some(override_dir.to_path_buf())
    } else if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(dirs::data_local_dir)
    } else {
        dirs::data_local_dir()
    }?;
    Some(base.join("Aether").join("cef-runtime"))
}

/// Returns the canonical `os_arch` identifier used by CEF / `download-cef`.
pub const fn current_cef_os_arch() -> &'static str {
    if cfg!(target_os = "windows") {
        if cfg!(target_arch = "aarch64") {
            "windowsarm64"
        } else if cfg!(target_arch = "x86") {
            "windows32"
        } else {
            "windows64"
        }
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "macosarm64"
        } else {
            "macosx64"
        }
    } else if cfg!(target_arch = "aarch64") {
        "linuxarm64"
    } else {
        "linux64"
    }
}

fn cef_versions_compatible(expected: &str, actual: &str) -> bool {
    let exp = expected.trim();
    let act = actual.trim();
    if exp == act {
        return true;
    }
    let exp_core = exp.split('+').next().unwrap_or(exp);
    let act_core = act.split('+').next().unwrap_or(act);
    exp_core == act_core
}

/// Validates `<dir>/archive.json` against `expected_cef_version`, current `os_arch` (when present
/// in the manifest), and verifies any listed `required_files`.
pub fn validate_archive_json(
    dir: &Path,
    expected_cef_version: &str,
) -> Result<ArchiveMetadata, BootstrapError> {
    validate_archive_json_for_arch(dir, expected_cef_version, current_cef_os_arch())
}

/// Validates `<dir>/archive.json` against `expected_cef_version`, `expected_os_arch` (when
/// `meta.os_arch` is specified), and verifies any listed `required_files`.
pub fn validate_archive_json_for_arch(
    dir: &Path,
    expected_cef_version: &str,
    expected_os_arch: &str,
) -> Result<ArchiveMetadata, BootstrapError> {
    let manifest_path = dir.join("archive.json");
    let raw = fs::read_to_string(&manifest_path).map_err(|e| {
        BootstrapError::InvalidArchiveManifest(format!(
            "unable to read {}: {e}",
            manifest_path.display()
        ))
    })?;
    let meta: ArchiveMetadata = serde_json::from_str(&raw).map_err(|e| {
        BootstrapError::InvalidArchiveManifest(format!(
            "malformed JSON in {}: {e}",
            manifest_path.display()
        ))
    })?;
    if let Some(ref actual_arch) = meta.os_arch {
        let norm_actual = actual_arch.trim().to_ascii_lowercase();
        let norm_expected = expected_os_arch.trim().to_ascii_lowercase();
        if norm_actual.is_empty() || norm_actual != norm_expected {
            return Err(BootstrapError::InvalidArchiveManifest(format!(
                "CEF archive.json os_arch mismatch: expected '{expected_os_arch}', found '{actual_arch}'"
            )));
        }
    }
    let actual_ver = meta.resolved_cef_version().ok_or_else(|| {
        BootstrapError::InvalidArchiveManifest(
            "archive.json missing cef_version and parseable cef_binary_<ver> name".to_string(),
        )
    })?;
    if !cef_versions_compatible(expected_cef_version, &actual_ver) {
        return Err(BootstrapError::VersionMismatch {
            expected: expected_cef_version.to_string(),
            actual: actual_ver,
        });
    }
    for rel in &meta.required_files {
        let (clean_rel, is_dir) = validate_zip_entry_path(rel)
            .map_err(|e| BootstrapError::InvalidArchiveManifest(e.to_string()))?;
        let candidate = dir.join(clean_rel);
        if is_dir {
            if !candidate.is_dir() {
                return Err(BootstrapError::MissingRuntimeArtifact(
                    candidate.display().to_string(),
                ));
            }
        } else if !candidate.is_file() {
            return Err(BootstrapError::MissingRuntimeArtifact(
                candidate.display().to_string(),
            ));
        }
    }
    Ok(meta)
}

/// Discovers and validates a CEF runtime from `CEF_PATH` and `%LOCALAPPDATA%\Aether\cef-runtime`.
pub fn discover_cef_runtime(
    cef_path_override: Option<&Path>,
    local_app_data_override: Option<&Path>,
    expected_cef_version: &str,
    os_arch: &str,
) -> Result<CefRuntimeDiscovery, BootstrapError> {
    let mut candidates: Vec<(PathBuf, RuntimeDiscoverySource)> = Vec::new();
    let env_cef_path = cef_path_override
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CEF_PATH").map(PathBuf::from));

    if let Some(p) = env_cef_path {
        candidates.push((p.clone(), RuntimeDiscoverySource::CefPathEnv));
        candidates.push((
            p.join(expected_cef_version).join(os_arch),
            RuntimeDiscoverySource::CefPathEnv,
        ));
    }

    if let Some(root) = default_cef_runtime_root(local_app_data_override) {
        candidates.push((
            root.join(expected_cef_version).join(os_arch),
            RuntimeDiscoverySource::LocalAppData,
        ));
        candidates.push((root, RuntimeDiscoverySource::LocalAppData));
    }

    let mut searched = Vec::with_capacity(candidates.len());
    let mut last_manifest_err: Option<BootstrapError> = None;
    for (dir, source) in candidates {
        searched.push(dir.clone());
        if dir.join("archive.json").is_file() {
            match validate_archive_json_for_arch(&dir, expected_cef_version, os_arch) {
                Ok(archive) => {
                    let resolved_cef_version = archive
                        .resolved_cef_version()
                        .unwrap_or_else(|| expected_cef_version.to_string());
                    return Ok(CefRuntimeDiscovery {
                        root_dir: dir,
                        source,
                        archive,
                        resolved_cef_version,
                    });
                }
                Err(err) => {
                    last_manifest_err = Some(err);
                }
            }
        }
    }

    if let Some(err) = last_manifest_err {
        return Err(err);
    }

    Err(BootstrapError::RuntimeNotFound {
        searched_paths: searched,
    })
}

fn normalize_sha256_hex(expected_hex: &str) -> Result<String, BootstrapError> {
    let norm = expected_hex.trim().to_ascii_lowercase();
    if norm.len() != 64 || !norm.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(BootstrapError::InvalidSpec(format!(
            "expected 64-character hex SHA-256 digest, got '{expected_hex}'"
        )));
    }
    Ok(norm)
}

/// Computes lowercase SHA-256 hex digest of a file using streaming 64 KiB reads.
pub fn compute_file_sha256(path: &Path) -> Result<String, BootstrapError> {
    let mut file = File::open(path)
        .map_err(|e| BootstrapError::Io(format!("failed to open {}: {e}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| BootstrapError::Io(format!("read error {}: {e}", path.display())))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Verifies that an in-memory byte slice matches `expected_hex` (SHA-256).
pub fn verify_bytes_sha256(bytes: &[u8], expected_hex: &str) -> Result<(), BootstrapError> {
    let expected = normalize_sha256_hex(expected_hex)?;
    let actual = hex::encode(Sha256::digest(bytes));
    if actual != expected {
        return Err(BootstrapError::ChecksumMismatch { expected, actual });
    }
    Ok(())
}

/// Verifies that `path` on disk matches `expected_hex` (SHA-256).
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), BootstrapError> {
    let expected = normalize_sha256_hex(expected_hex)?;
    let actual = compute_file_sha256(path)?;
    if actual != expected {
        return Err(BootstrapError::ChecksumMismatch { expected, actual });
    }
    Ok(())
}

/// Specification of a downloadable signed Aether CEF runtime bundle for the Thin Installer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CefRuntimeArtifactSpec {
    pub cef_version: String,
    pub chromium_version: String,
    pub os_arch: String,
    pub download_url: String,
    pub expected_sha256: String,
    pub archive_file_name: String,
    pub required_files: Vec<String>,
}

/// Planned bootstrap action returned by [`RuntimeBootstrapOrchestrator::plan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BootstrapAction {
    /// Existing verified runtime found on disk; no download needed.
    UseExisting(CefRuntimeDiscovery),
    /// Runtime missing or mismatched; Thin Installer must download & extract into `target_dir`.
    InstallRequired {
        target_dir: PathBuf,
        artifact: CefRuntimeArtifactSpec,
    },
}

/// Orchestrates Thin-Installer discovery, SHA-256 verification, and atomic extraction.
#[derive(Debug, Default)]
pub struct RuntimeBootstrapOrchestrator;

impl RuntimeBootstrapOrchestrator {
    /// Plans whether an existing CEF runtime can be reused or needs Thin-Installer provisioning.
    pub fn plan(
        cef_path_override: Option<&Path>,
        local_app_data_override: Option<&Path>,
        artifact: &CefRuntimeArtifactSpec,
    ) -> Result<BootstrapAction, BootstrapError> {
        let _ = normalize_sha256_hex(&artifact.expected_sha256)?;
        let parsed_url = url::Url::parse(artifact.download_url.trim()).map_err(|e| {
            BootstrapError::InvalidSpec(format!(
                "invalid CEF artifact download_url '{}': {e}",
                artifact.download_url
            ))
        })?;
        if parsed_url.scheme() != "https" || parsed_url.host_str().is_none() {
            return Err(BootstrapError::InvalidSpec(format!(
                "CEF artifact download_url must use https:// with a host: '{}'",
                artifact.download_url
            )));
        }

        if let Ok(found) = discover_cef_runtime(
            cef_path_override,
            local_app_data_override,
            &artifact.cef_version,
            &artifact.os_arch,
        ) {
            for req in &artifact.required_files {
                let (clean, is_dir) = validate_zip_entry_path(req)
                    .map_err(|e| BootstrapError::InvalidSpec(e.to_string()))?;
                let candidate = found.root_dir.join(clean);
                let present = if is_dir {
                    candidate.is_dir()
                } else {
                    candidate.is_file()
                };
                if !present {
                    return Ok(BootstrapAction::InstallRequired {
                        target_dir: found.root_dir,
                        artifact: artifact.clone(),
                    });
                }
            }
            return Ok(BootstrapAction::UseExisting(found));
        }

        let target_dir = default_cef_runtime_root(local_app_data_override)
            .ok_or_else(|| {
                BootstrapError::InvalidSpec("unable to resolve local app data directory".into())
            })?
            .join(&artifact.cef_version)
            .join(&artifact.os_arch);

        Ok(BootstrapAction::InstallRequired {
            target_dir,
            artifact: artifact.clone(),
        })
    }
}

/// Verifies `expected_sha256`, extracts `archive_bytes` (ZIP) into a staging directory,
/// validates `archive.json` + `required_files`, and atomically promotes staging -> `dest_dir`.
pub fn stage_and_extract_runtime_zip(
    archive_bytes: &[u8],
    expected_sha256: &str,
    dest_dir: &Path,
    expected_cef_version: &str,
    required_files: &[&str],
) -> Result<CefRuntimeDiscovery, BootstrapError> {
    verify_bytes_sha256(archive_bytes, expected_sha256)?;

    let parent = dest_dir.parent().ok_or_else(|| {
        BootstrapError::InvalidSpec(format!(
            "destination directory '{}' has no parent",
            dest_dir.display()
        ))
    })?;
    fs::create_dir_all(parent)
        .map_err(|e| BootstrapError::Io(format!("failed to create {}: {e}", parent.display())))?;

    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static STAGING_SEQ: AtomicU64 = AtomicU64::new(0);

    let pid = std::process::id();
    let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let unique_tag = format!("{pid}-{seq}-{nanos}");
    let staging = parent.join(format!(".cef-staging-{unique_tag}"));
    let backup = parent.join(format!(".cef-backup-{unique_tag}"));
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }

    if let Err(err) = extract_zip_bounded(
        archive_bytes,
        &staging,
        MAX_RUNTIME_FILES,
        MAX_RUNTIME_UNCOMPRESSED_BYTES,
    ) {
        let _ = fs::remove_dir_all(&staging);
        return Err(BootstrapError::Io(err.to_string()));
    }

    let archive = match validate_archive_json(&staging, expected_cef_version) {
        Ok(meta) => meta,
        Err(err) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(err);
        }
    };

    for req in required_files {
        let (clean_rel, is_dir) = match validate_zip_entry_path(req) {
            Ok(v) => v,
            Err(err) => {
                let _ = fs::remove_dir_all(&staging);
                return Err(BootstrapError::InvalidSpec(err.to_string()));
            }
        };
        let candidate = staging.join(clean_rel);
        let present = if is_dir {
            candidate.is_dir()
        } else {
            candidate.is_file()
        };
        if !present {
            let _ = fs::remove_dir_all(&staging);
            return Err(BootstrapError::MissingRuntimeArtifact((*req).to_string()));
        }
    }

    // Atomic backup-and-rollback swap so a failed rename never leaves `dest_dir` deleted.
    let had_existing = dest_dir.exists();
    if had_existing {
        fs::rename(dest_dir, &backup).map_err(|e| {
            let _ = fs::remove_dir_all(&staging);
            BootstrapError::Io(format!(
                "failed to back up existing runtime dir {}: {e}",
                dest_dir.display()
            ))
        })?;
    }

    if let Err(e) = fs::rename(&staging, dest_dir) {
        if had_existing {
            let _ = fs::rename(&backup, dest_dir);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(BootstrapError::Io(format!(
            "failed to promote staging runtime to {}: {e}",
            dest_dir.display()
        )));
    }
    if had_existing {
        let _ = fs::remove_dir_all(&backup);
    }

    let resolved_cef_version = archive
        .resolved_cef_version()
        .unwrap_or_else(|| expected_cef_version.to_string());

    Ok(CefRuntimeDiscovery {
        root_dir: dest_dir.to_path_buf(),
        source: RuntimeDiscoverySource::ThinInstallerTarget,
        archive,
        resolved_cef_version,
    })
}
