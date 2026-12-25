use aether_platform::{BiometricOutcome, PlatformError, PlatformSecureStore};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

/// Required POSIX mode (`0o700`) for user-private directories.
pub const POSIX_PRIVATE_DIR_MODE: u32 = 0o700;

/// Required POSIX mode (`0o600`) for user-private secret files.
pub const POSIX_PRIVATE_FILE_MODE: u32 = 0o600;

/// Planned POSIX filesystem permissions for a directory or secret file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PosixPermissionPlan {
    pub path: PathBuf,
    pub is_dir: bool,
    pub mode: u32,
}

impl PosixPermissionPlan {
    /// Plans `0o700` for directories and `0o600` for regular files.
    pub fn for_path(path: impl Into<PathBuf>, is_dir: bool) -> Self {
        Self {
            path: path.into(),
            is_dir,
            mode: if is_dir {
                POSIX_PRIVATE_DIR_MODE
            } else {
                POSIX_PRIVATE_FILE_MODE
            },
        }
    }

    /// Validates that an observed POSIX mode has no group/other bits set (`mode & 0o077 == 0`)
    /// and includes owner read/write (plus execute for directories).
    pub fn validate_observed_mode(&self, observed_mode: u32) -> Result<(), PlatformError> {
        let perms = observed_mode & 0o777;
        if (perms & 0o077) != 0 {
            return Err(PlatformError::PermissionDenied(format!(
                "insecure POSIX mode {:04o} on '{}': group/other permissions must be 0",
                perms,
                self.path.display()
            )));
        }
        if perms != self.mode {
            return Err(PlatformError::PermissionDenied(format!(
                "unexpected POSIX mode {:04o} on '{}' (expected {:04o})",
                perms,
                self.path.display(),
                self.mode
            )));
        }
        Ok(())
    }

    /// Applies the planned `0o700`/`0o600` mode on Unix hosts.
    pub fn apply(&self) -> Result<(), PlatformError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(self.mode))
                .map_err(|e| {
                    PlatformError::PermissionDenied(format!(
                        "chmod {:04o} '{}' failed: {e}",
                        self.mode,
                        self.path.display()
                    ))
                })
        }
        #[cfg(not(unix))]
        {
            Err(PlatformError::Unsupported(format!(
                "POSIX permission hardening is only available on Unix (path: '{}')",
                self.path.display()
            )))
        }
    }
}

/// Abstract backend contract for Linux `oo7` / Freedesktop `org.freedesktop.secrets` SecretService.
pub trait SecretServiceBackend: Send + Sync {
    /// Returns the backend identifier (e.g. `"oo7-dbus"`, `"in-memory-secret-service"`).
    fn backend_name(&self) -> &str;

    /// Returns `false` when no real SecretService/`oo7` backend is wired.
    fn is_available(&self) -> bool {
        true
    }

    /// Stores a secret under `(service, account)`.
    fn store_secret(
        &self,
        service: &str,
        account: &str,
        secret: &[u8],
    ) -> Result<(), PlatformError>;

    /// Looks up a secret under `(service, account)`.
    fn lookup_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError>;

    /// Deletes a secret under `(service, account)`, returning `true` if one existed.
    fn delete_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError>;
}

type SecretEntryMap = HashMap<(String, String), Zeroizing<Vec<u8>>>;

/// Portable in-memory `oo7` / SecretService backend for deterministic cross-platform tests.
#[derive(Debug, Default)]
pub struct InMemorySecretServiceBackend {
    entries: Mutex<SecretEntryMap>,
}

impl InMemorySecretServiceBackend {
    /// Creates an empty in-memory SecretService backend.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretServiceBackend for InMemorySecretServiceBackend {
    fn backend_name(&self) -> &str {
        "in-memory-oo7-secret-service"
    }

    fn store_secret(
        &self,
        service: &str,
        account: &str,
        secret: &[u8],
    ) -> Result<(), PlatformError> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        guard.insert(
            (service.to_string(), account.to_string()),
            Zeroizing::new(secret.to_vec()),
        );
        Ok(())
    }

    fn lookup_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError> {
        let guard = self
            .entries
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Ok(guard
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }

    fn delete_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Ok(guard
            .remove(&(service.to_string(), account.to_string()))
            .is_some())
    }
}

/// Fail-closed default backend used when no D-Bus SecretService/`oo7` implementation is wired.
#[derive(Debug, Default)]
pub struct UnsupportedSecretServiceBackend;

impl SecretServiceBackend for UnsupportedSecretServiceBackend {
    fn backend_name(&self) -> &str {
        "unsupported-unwired-secret-service"
    }

    fn is_available(&self) -> bool {
        false
    }

    fn store_secret(
        &self,
        _service: &str,
        _account: &str,
        _secret: &[u8],
    ) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported(
            "Linux SecretService/oo7 D-Bus backend is not wired; refusing in-memory secret storage"
                .to_string(),
        ))
    }

    fn lookup_secret(
        &self,
        _service: &str,
        _account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError> {
        Err(PlatformError::Unsupported(
            "Linux SecretService/oo7 D-Bus backend is not wired".to_string(),
        ))
    }

    fn delete_secret(&self, _service: &str, _account: &str) -> Result<bool, PlatformError> {
        Err(PlatformError::Unsupported(
            "Linux SecretService/oo7 D-Bus backend is not wired".to_string(),
        ))
    }
}

/// Linux [`PlatformSecureStore`] pairing a SecretService/`oo7` adapter contract with
/// `0o700`/`0o600` POSIX permission enforcement on local keyring metadata/fallback paths.
pub struct LinuxSecureStore {
    backend: Arc<dyn SecretServiceBackend>,
    keyring_dir: PathBuf,
}

impl Default for LinuxSecureStore {
    fn default() -> Self {
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".local").join("share"))
            })
            .unwrap_or_default();
        let keyring_dir = if base.as_os_str().is_empty() {
            PathBuf::new()
        } else {
            base.join("aether-browser").join("keyring")
        };
        // Default fails closed rather than silently storing secrets in RAM.
        Self::new(Arc::new(UnsupportedSecretServiceBackend), keyring_dir)
    }
}

impl LinuxSecureStore {
    /// Creates a [`LinuxSecureStore`] with an explicit [`SecretServiceBackend`] and directory.
    pub fn new(backend: Arc<dyn SecretServiceBackend>, keyring_dir: impl Into<PathBuf>) -> Self {
        Self {
            backend,
            keyring_dir: keyring_dir.into(),
        }
    }

    /// Returns the name of the configured SecretService/`oo7` backend.
    pub fn backend_name(&self) -> &str {
        self.backend.backend_name()
    }

    /// Plans the POSIX permissions (`0o700` dir, `0o600` file) for storing `(service, account)`.
    pub fn plan_entry_permissions(&self, service: &str, account: &str) -> [PosixPermissionPlan; 2] {
        let mut hasher = Sha256::new();
        hasher.update(b"aether-platform-linux:entry:v1:");
        hasher.update(service.as_bytes());
        hasher.update([0]);
        hasher.update(account.as_bytes());
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        let file_path = self.keyring_dir.join(format!("{hex}.oo7"));
        [
            PosixPermissionPlan::for_path(&self.keyring_dir, true),
            PosixPermissionPlan::for_path(file_path, false),
        ]
    }

    /// Returns the directory path used for local keyring permission hardening.
    pub fn keyring_dir(&self) -> &Path {
        &self.keyring_dir
    }
}

fn validate_key_parts(service: &str, account: &str) -> Result<(), PlatformError> {
    if service.trim().is_empty() || account.trim().is_empty() {
        return Err(PlatformError::InvalidInput(
            "service and account must be non-empty".to_string(),
        ));
    }
    Ok(())
}

impl PlatformSecureStore for LinuxSecureStore {
    fn set_secret(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), PlatformError> {
        validate_key_parts(service, account)?;
        if !self.backend.is_available() {
            return Err(PlatformError::Unsupported(
                "Linux SecretService/oo7 D-Bus backend is not wired; refusing in-memory secret storage"
                    .to_string(),
            ));
        }
        if self.keyring_dir.as_os_str().is_empty() {
            return Err(PlatformError::NotFound(
                "XDG_DATA_HOME and HOME are unset; refusing temp_dir fallback for keyring"
                    .to_string(),
            ));
        }
        let dir_plan = PosixPermissionPlan::for_path(&self.keyring_dir, true);
        if !self.keyring_dir.exists() {
            std::fs::create_dir_all(&self.keyring_dir).map_err(|e| {
                PlatformError::PermissionDenied(format!(
                    "create_dir_all '{}' failed: {e}",
                    self.keyring_dir.display()
                ))
            })?;
        }
        dir_plan.apply()?;
        self.backend.store_secret(service, account, secret)
    }

    fn get_secret(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, PlatformError> {
        validate_key_parts(service, account)?;
        self.backend.lookup_secret(service, account)
    }

    fn delete_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError> {
        validate_key_parts(service, account)?;
        self.backend.delete_secret(service, account)
    }

    fn has_secret(&self, service: &str, account: &str) -> Result<bool, PlatformError> {
        Ok(self.get_secret(service, account)?.is_some())
    }

    fn is_biometric_available(&self) -> bool {
        false
    }

    fn authenticate_biometric(&self, reason: &str) -> Result<BiometricOutcome, PlatformError> {
        if reason.trim().is_empty() {
            return Err(PlatformError::InvalidInput(
                "biometric prompt reason cannot be empty".to_string(),
            ));
        }
        Ok(BiometricOutcome::Unavailable)
    }
}
