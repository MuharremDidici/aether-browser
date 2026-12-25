use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use arti_client::config::BridgeConfigBuilder;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeLineError {
    pub index: usize,
    pub line: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedBridges {
    pub valid_lines: Vec<String>,
    pub builders: Vec<BridgeConfigBuilder>,
    pub transports: Vec<String>,
    pub warnings: Vec<BridgeLineError>,
}

const ALLOWED_PT_BINARY_BASES: &[&str] = &[
    "obfs4proxy",
    "snowflake-client",
    "webtunnel-client",
    "conjure-client",
];

pub(super) fn allowed_pt_binary_name(transport: &str) -> Option<&'static str> {
    match transport.trim().to_ascii_lowercase().as_str() {
        "obfs4" | "meek_lite" => Some("obfs4proxy"),
        "snowflake" => Some("snowflake-client"),
        "webtunnel" => Some("webtunnel-client"),
        "conjure" => Some("conjure-client"),
        _ => None,
    }
}

fn pt_binary_filename(base_name: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("{base_name}.exe")
    } else {
        base_name.to_string()
    }
}

fn is_allowed_pt_filename(file_name: &str) -> bool {
    if file_name.is_empty()
        || file_name.contains(['/', '\\', ':', '\0'])
        || file_name.chars().any(char::is_control)
    {
        return false;
    }
    let mut comps = Path::new(file_name).components();
    if !matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None)) {
        return false;
    }
    let stem = if cfg!(target_os = "windows") {
        let Some(s) = file_name
            .strip_suffix(".exe")
            .or_else(|| file_name.strip_suffix(".EXE"))
        else {
            return false;
        };
        s
    } else {
        file_name
    };
    ALLOWED_PT_BINARY_BASES
        .iter()
        .any(|allowed| stem.eq_ignore_ascii_case(allowed))
}

fn is_symlink_or_reparse(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// Ensures `child` is strictly inside `parent` using a trailing path separator check so
/// sibling directories such as `<root>/pt-evil/obfs4proxy` can never match `<root>/pt`.
pub(super) fn is_strictly_contained_with_sep(parent: &Path, child: &Path) -> bool {
    if !parent.is_absolute() || !child.is_absolute() || child == parent {
        return false;
    }
    if !child.starts_with(parent) {
        return false;
    }
    let parent_str = parent.to_string_lossy();
    let child_str = child.to_string_lossy();
    let sep = std::path::MAIN_SEPARATOR;
    let prefix = if parent_str.ends_with(sep) || (cfg!(windows) && parent_str.ends_with('/')) {
        parent_str.into_owned()
    } else {
        format!("{parent_str}{sep}")
    };
    if cfg!(windows) {
        child_str
            .to_ascii_lowercase()
            .starts_with(&prefix.to_ascii_lowercase())
    } else {
        child_str.starts_with(&prefix)
    }
}

/// Hard upper bound on serialized Tor bridge cache files read from disk (256 KiB).
const MAX_BRIDGE_CACHE_FILE_BYTES: u64 = 256 * 1024;

/// Verifies a pluggable transport directory under user-writable `<data_dir>/pt`.
///
/// Trust boundary note:
/// - `<exe_dir>/pt` is always preferred over `<data_dir>/pt` so user-writable state cannot
///   shadow the installed application binaries.
/// - On Unix, `<data_dir>/pt` must not be group- or world-writable (`mode & 0o022 == 0`).
/// - On Windows, operators/installers should restrict ACLs on `<data_dir>/pt` to the owning user,
///   SYSTEM, and Administrators; callers launching a PT binary should additionally pass an
///   Authenticode or pinned SHA-256 verifier via `resolve_pt_binary_path_with_verifier`.
fn check_data_dir_pt_acl(pt_dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::symlink_metadata(pt_dir)
            .map_err(|e| format!("failed checking permissions on '{}': {e}", pt_dir.display()))?
            .permissions()
            .mode();
        if (mode & 0o022) != 0 {
            return Err(format!(
                "pluggable transport directory '{}' must not be group- or world-writable (mode {mode:o})",
                pt_dir.display()
            ));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pt_dir;
    }
    Ok(())
}

/// Computes lowercase hex SHA-256 of a file using an open handle bounded to 128 MiB so
/// pre-launch integrity checks require no extra dependencies.
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    use std::io::Read;
    const MAX_PT_BINARY_BYTES: u64 = 128 * 1024 * 1024;
    let file = std::fs::File::open(path)
        .map_err(|e| format!("failed opening pluggable transport binary '{}': {e}", path.display()))?;
    let mut hasher = Sha256State::new();
    let mut limited = file.take(MAX_PT_BINARY_BYTES + 1);
    let mut buf = [0u8; 8192];
    let mut total = 0u64;
    loop {
        let n = limited
            .read(&mut buf)
            .map_err(|e| format!("failed reading pluggable transport binary '{}': {e}", path.display()))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_PT_BINARY_BYTES {
            return Err(format!(
                "pluggable transport binary '{}' exceeds 128 MiB size limit",
                path.display()
            ));
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

/// Pre-launch integrity verification hook for pluggable transport binaries.
/// Verifies a pinned lowercase/uppercase SHA-256 hex digest when supplied, and rejects empty files.
pub fn verify_pt_binary_file(path: &Path, expected_sha256_hex: Option<&str>) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("failed inspecting pluggable transport binary '{}': {e}", path.display()))?;
    if is_symlink_or_reparse(&meta) || !meta.is_file() || meta.len() == 0 {
        return Err(format!(
            "pluggable transport binary '{}' is invalid, empty, or a reparse point",
            path.display()
        ));
    }
    if let Some(expected) = expected_sha256_hex.map(str::trim).filter(|s| !s.is_empty()) {
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid pinned SHA-256 hex digest format for pluggable transport".into());
        }
        let actual = sha256_file_hex(path)?;
        let expected_lower = expected.to_ascii_lowercase();
        if !bool::from(subtle::ConstantTimeEq::ct_eq(
            actual.as_bytes(),
            expected_lower.as_bytes(),
        )) {
            return Err(format!(
                "pluggable transport binary '{}' failed SHA-256 integrity verification",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Minimal FIPS 180-4 SHA-256 implementation (zero external crate dependency).
struct Sha256State {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256State {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for (&k_i, &w_i) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k_i)
                .wrapping_add(w_i);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = need.min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                Self::compress(&mut self.h, &self.buf);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().unwrap();
            Self::compress(&mut self.h, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let pad = 64 - self.buf_len;
            self.update(&vec![0u8; pad]);
        }
        let zeros = 56 - self.buf_len;
        self.buf[self.buf_len..self.buf_len + zeros].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        Self::compress(&mut self.h, &self.buf);
        let mut out = String::with_capacity(64);
        for word in self.h {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }
}

/// Strictly resolves an allowlisted pluggable transport binary, preferring installed
/// `<exe_dir>/pt/<name>(.exe)` BEFORE user-writable `<data_dir>/pt/<name>(.exe)`.
/// Never passes unqualified names that search OS `PATH` or CWD, and rejects symlinks,
/// NTFS reparse points/junctions, non-regular files, and path escapes.
pub fn resolve_pt_binary_path(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    transport: &str,
) -> Result<PathBuf, String> {
    resolve_pt_binary_path_with_verifier(data_dir, exe_dir, transport, |path| {
        verify_pt_binary_file(path, None)
    })
}

/// Variant of `resolve_pt_binary_path` that runs a caller-supplied Authenticode or pinned
/// SHA-256 verification hook against the canonicalized candidate before returning it.
pub fn resolve_pt_binary_path_with_verifier<F>(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    transport: &str,
    verifier: F,
) -> Result<PathBuf, String>
where
    F: Fn(&Path) -> Result<(), String>,
{
    let base_name = allowed_pt_binary_name(transport)
        .ok_or_else(|| format!("unsupported Tor pluggable transport '{transport}'"))?;
    let file_name = pt_binary_filename(base_name);
    resolve_pt_binary_file_with_verifier(data_dir, exe_dir, &file_name, verifier)
}

#[cfg(test)]
pub(super) fn resolve_pt_binary_file(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    file_name: &str,
) -> Result<PathBuf, String> {
    resolve_pt_binary_file_with_verifier(data_dir, exe_dir, file_name, |path| {
        verify_pt_binary_file(path, None)
    })
}

pub(super) fn resolve_pt_binary_file_with_verifier<F>(
    data_dir: &Path,
    exe_dir: Option<&Path>,
    file_name: &str,
    verifier: F,
) -> Result<PathBuf, String>
where
    F: Fn(&Path) -> Result<(), String>,
{
    if !is_allowed_pt_filename(file_name) {
        return Err(format!(
            "rejected disallowed pluggable transport executable name '{file_name}'"
        ));
    }

    // Prefer installed `<exe_dir>/pt` over user-writable `<data_dir>/pt` to prevent shadowing.
    let mut roots: Vec<(&Path, bool)> = Vec::with_capacity(2);
    if let Some(dir) = exe_dir.filter(|p| !p.as_os_str().is_empty()) {
        roots.push((dir, false));
    }
    if !data_dir.as_os_str().is_empty() {
        roots.push((data_dir, true));
    }

    for (root, is_user_writable_data_dir) in roots {
        let Ok(canon_root) = std::fs::canonicalize(root) else {
            continue;
        };
        let pt_dir = canon_root.join("pt");
        let pt_meta = match std::fs::symlink_metadata(&pt_dir) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(format!(
                    "failed inspecting pluggable transport directory '{}': {e}",
                    pt_dir.display()
                ));
            }
        };
        if is_symlink_or_reparse(&pt_meta) {
            return Err(format!(
                "pluggable transport directory '{}' must not be a symlink or reparse point",
                pt_dir.display()
            ));
        }
        if !pt_meta.is_dir() {
            return Err(format!(
                "pluggable transport path '{}' is not a directory",
                pt_dir.display()
            ));
        }
        if is_user_writable_data_dir {
            check_data_dir_pt_acl(&pt_dir)?;
        }
        let canon_pt_dir = std::fs::canonicalize(&pt_dir).map_err(|e| {
            format!(
                "failed canonicalizing pluggable transport directory '{}': {e}",
                pt_dir.display()
            )
        })?;
        if !is_strictly_contained_with_sep(&canon_root, &canon_pt_dir) {
            return Err(format!(
                "pluggable transport directory '{}' escaped allowed root '{}'",
                canon_pt_dir.display(),
                canon_root.display()
            ));
        }

        let candidate = canon_pt_dir.join(file_name);
        let cand_meta = match std::fs::symlink_metadata(&candidate) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(format!(
                    "failed inspecting pluggable transport binary '{}': {e}",
                    candidate.display()
                ));
            }
        };
        if is_symlink_or_reparse(&cand_meta) {
            return Err(format!(
                "pluggable transport binary '{}' must not be a symlink or reparse point",
                candidate.display()
            ));
        }
        if !cand_meta.is_file() {
            return Err(format!(
                "pluggable transport path '{}' is not a regular file",
                candidate.display()
            ));
        }
        let canon_cand = std::fs::canonicalize(&candidate).map_err(|e| {
            format!(
                "failed canonicalizing pluggable transport binary '{}': {e}",
                candidate.display()
            )
        })?;
        if !is_strictly_contained_with_sep(&canon_pt_dir, &canon_cand)
            || !is_strictly_contained_with_sep(&canon_root, &canon_cand)
        {
            return Err(format!(
                "pluggable transport binary '{}' escaped allowed pt directory '{}'",
                canon_cand.display(),
                canon_pt_dir.display()
            ));
        }
        verifier(&canon_cand)?;
        return Ok(canon_cand);
    }

    Err(format!(
        "pluggable transport binary '{file_name}' not found under canonicalized <exe_dir>/pt or <data_dir>/pt"
    ))
}

/// Parses Tor bridge / pluggable transport lines using Arti's `BridgeConfigBuilder`.
/// Blank lines and `#` comments are skipped; malformed lines are ignored gracefully and
/// returned as structured `BridgeLineError` warnings.
pub fn parse_tor_bridge_lines(lines: &[String]) -> ParsedBridges {
    let mut out = ParsedBridges::default();
    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.chars().any(|c| c.is_control() && c != '\t') {
            out.warnings.push(BridgeLineError {
                index: idx,
                line: trimmed.chars().take(120).collect(),
                reason: "bridge line contains disallowed control characters".into(),
            });
            continue;
        }
        let builder = match BridgeConfigBuilder::from_str(trimmed) {
            Ok(b) => b,
            Err(err) => {
                out.warnings.push(BridgeLineError {
                    index: idx,
                    line: trimmed.chars().take(120).collect(),
                    reason: format!("invalid bridge line: {err}"),
                });
                continue;
            }
        };
        let built = match builder.build() {
            Ok(cfg) => cfg,
            Err(err) => {
                out.warnings.push(BridgeLineError {
                    index: idx,
                    line: trimmed.chars().take(120).collect(),
                    reason: format!("invalid bridge configuration: {err}"),
                });
                continue;
            }
        };
        let canonical = built.to_string();
        if out
            .valid_lines
            .iter()
            .any(|existing| existing == &canonical)
        {
            continue;
        }
        if let Some(tp) = builder.get_transport() {
            let tp_clean = tp.trim();
            if !tp_clean.is_empty()
                && tp_clean != "-"
                && !tp_clean.eq_ignore_ascii_case("bridge")
                && !out
                    .transports
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(tp_clean))
            {
                out.transports.push(tp_clean.to_string());
            }
        }
        out.valid_lines.push(canonical);
        out.builders.push(builder);
    }
    out
}

pub(crate) fn sanitize_bridge_lines(lines: &[String]) -> Vec<String> {
    parse_tor_bridge_lines(lines).valid_lines
}

pub const DEFAULT_DIRECT_PROBE_TIMEOUT_MS: u64 = 10_000;
pub const DEFAULT_STALL_BOOTSTRAP_PCT: u8 = 25;
pub const DEFAULT_BRIDGE_CACHE_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;
pub const BRIDGE_CACHE_VERSION: u32 = 1;
const MAX_CACHED_BRIDGES: usize = 64;

/// Supported Tor pluggable transport families for censored-region bridge discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TorBridgeTransport {
    #[serde(rename = "obfs4")]
    Obfs4,
    #[serde(rename = "webtunnel")]
    WebTunnel,
    #[serde(rename = "snowflake")]
    Snowflake,
    #[serde(rename = "meek_lite")]
    MeekLite,
    #[serde(rename = "conjure")]
    Conjure,
    #[serde(rename = "direct")]
    Direct,
}

impl TorBridgeTransport {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Obfs4 => "obfs4",
            Self::WebTunnel => "webtunnel",
            Self::Snowflake => "snowflake",
            Self::MeekLite => "meek_lite",
            Self::Conjure => "conjure",
            Self::Direct => "direct",
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "obfs4" => Some(Self::Obfs4),
            "webtunnel" | "web-tunnel" => Some(Self::WebTunnel),
            "snowflake" => Some(Self::Snowflake),
            "meek_lite" | "meek-lite" | "meek" => Some(Self::MeekLite),
            "conjure" => Some(Self::Conjure),
            "direct" | "vanilla" | "bridge" => Some(Self::Direct),
            _ => None,
        }
    }

    pub const fn pt_binary_name(&self) -> Option<&'static str> {
        match self {
            Self::Obfs4 | Self::MeekLite => Some("obfs4proxy"),
            Self::WebTunnel => Some("webtunnel-client"),
            Self::Snowflake => Some("snowflake-client"),
            Self::Conjure => Some("conjure-client"),
            Self::Direct => None,
        }
    }
}

/// Validates and classifies a single Tor bridge line into its canonical string and
/// `TorBridgeTransport` (`obfs4`, `webtunnel`, `snowflake`, `meek_lite`, `conjure`, or `direct`).
pub fn classify_bridge_transport(raw_line: &str) -> Result<(String, TorBridgeTransport), String> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Err("bridge line is empty or a comment".into());
    }
    if trimmed.chars().any(|c| c.is_control() && c != '\t') {
        return Err("bridge line contains disallowed control characters".into());
    }
    let builder = BridgeConfigBuilder::from_str(trimmed)
        .map_err(|e| format!("invalid bridge line syntax: {e}"))?;
    let built = builder
        .build()
        .map_err(|e| format!("invalid bridge configuration: {e}"))?;
    let canonical = built.to_string();

    let transport = match builder.get_transport().map(str::trim) {
        None | Some("") | Some("-") => TorBridgeTransport::Direct,
        Some(tp) if tp.eq_ignore_ascii_case("bridge") => TorBridgeTransport::Direct,
        Some(tp) => TorBridgeTransport::parse_str(tp)
            .ok_or_else(|| format!("unsupported Tor pluggable transport '{tp}'"))?,
    };
    Ok((canonical, transport))
}

/// State machine phases for automated Tor bridge discovery in censored networks.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BridgeDiscoveryState {
    #[default]
    Idle,
    ProbingDirect {
        started_at_ms: u64,
    },
    DirectConnected,
    CensoredFallback {
        reason: String,
        triggered_at_ms: u64,
    },
    FetchingBridges {
        transport: TorBridgeTransport,
        attempt: u32,
    },
    BridgesReady {
        active_transport: TorBridgeTransport,
        bridge_count: usize,
    },
    Failed {
        error: String,
    },
}

/// Validated cached bridge record stored locally for fast subsequent reconnects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedBridgeRecord {
    pub line: String,
    pub transport: TorBridgeTransport,
    pub added_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_ms: Option<u64>,
}

/// Versioned serialized envelope for locally cached discovered Tor bridges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorBridgeCacheEnvelope {
    pub version: u32,
    pub updated_at_ms: u64,
    pub expires_at_ms: u64,
    pub bridges: Vec<CachedBridgeRecord>,
}

/// State machine driving direct-guard probing -> censored fallback -> pluggable transport
/// classification (`obfs4`/`webtunnel`/`snowflake`/`meek_lite`/`conjure`) -> local bridge cache
/// serialization & validation.
#[derive(Debug, Clone)]
pub struct TorBridgeDiscovery {
    state: BridgeDiscoveryState,
    probe_timeout_ms: u64,
    stall_threshold_pct: u8,
    cache_ttl_ms: u64,
    preferred_transports: Vec<TorBridgeTransport>,
    cached_bridges: Vec<CachedBridgeRecord>,
    cache_updated_at_ms: u64,
}

impl Default for TorBridgeDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl TorBridgeDiscovery {
    pub fn new() -> Self {
        Self {
            state: BridgeDiscoveryState::Idle,
            probe_timeout_ms: DEFAULT_DIRECT_PROBE_TIMEOUT_MS,
            stall_threshold_pct: DEFAULT_STALL_BOOTSTRAP_PCT,
            cache_ttl_ms: DEFAULT_BRIDGE_CACHE_TTL_MS,
            preferred_transports: vec![
                TorBridgeTransport::WebTunnel,
                TorBridgeTransport::Snowflake,
                TorBridgeTransport::Obfs4,
                TorBridgeTransport::MeekLite,
                TorBridgeTransport::Conjure,
            ],
            cached_bridges: Vec::new(),
            cache_updated_at_ms: 0,
        }
    }

    pub fn with_probe_thresholds(
        mut self,
        probe_timeout_ms: u64,
        stall_threshold_pct: u8,
        cache_ttl_ms: u64,
    ) -> Self {
        self.probe_timeout_ms = probe_timeout_ms.max(100);
        self.stall_threshold_pct = stall_threshold_pct.clamp(1, 99);
        self.cache_ttl_ms = cache_ttl_ms.max(1_000);
        self
    }

    pub fn state(&self) -> &BridgeDiscoveryState {
        &self.state
    }

    pub fn cached_bridges(&self) -> &[CachedBridgeRecord] {
        &self.cached_bridges
    }

    pub fn cached_bridge_lines(&self) -> Vec<String> {
        self.cached_bridges.iter().map(|b| b.line.clone()).collect()
    }

    pub fn cached_bridges_for(&self, transport: TorBridgeTransport) -> Vec<String> {
        self.cached_bridges
            .iter()
            .filter(|b| b.transport == transport)
            .map(|b| b.line.clone())
            .collect()
    }

    /// Enters the initial direct Tor guard probe phase.
    pub fn start_probe(&mut self, now_ms: u64) -> &BridgeDiscoveryState {
        self.state = BridgeDiscoveryState::ProbingDirect {
            started_at_ms: now_ms,
        };
        &self.state
    }

    /// Updates probe state from Arti bootstrap progress; triggers `CensoredFallback` if direct
    /// bootstrap stalls below `stall_threshold_pct` past `probe_timeout_ms`.
    pub fn record_probe_progress(
        &mut self,
        bootstrap_pct: u8,
        now_ms: u64,
    ) -> &BridgeDiscoveryState {
        if bootstrap_pct >= 100 {
            self.state = BridgeDiscoveryState::DirectConnected;
            return &self.state;
        }
        if let BridgeDiscoveryState::ProbingDirect { started_at_ms } = self.state {
            let elapsed = now_ms.saturating_sub(started_at_ms);
            if elapsed >= self.probe_timeout_ms && bootstrap_pct < self.stall_threshold_pct {
                self.state = BridgeDiscoveryState::CensoredFallback {
                    reason: format!(
                        "direct Tor guard probe stalled at {bootstrap_pct}% after {elapsed}ms"
                    ),
                    triggered_at_ms: now_ms,
                };
            }
        }
        &self.state
    }

    /// Immediately transitions from probing into `CensoredFallback` on explicit guard failure
    /// (e.g. TCP RST, TLS block, or unreachable directory guards).
    pub fn record_probe_failure(
        &mut self,
        reason: impl Into<String>,
        now_ms: u64,
    ) -> &BridgeDiscoveryState {
        let msg = reason.into();
        let clean_reason = if msg.trim().is_empty() {
            "direct Tor guards blocked or unreachable".to_string()
        } else {
            msg
        };
        self.state = BridgeDiscoveryState::CensoredFallback {
            reason: clean_reason,
            triggered_at_ms: now_ms,
        };
        &self.state
    }

    /// Advances from `CensoredFallback` (or retries from `FetchingBridges`) to fetch bridges for
    /// `transport_hint` or the next prioritized transport (`webtunnel` -> `snowflake` -> `obfs4`
    /// -> `meek_lite` -> `conjure`).
    pub fn begin_bridge_fetch(
        &mut self,
        transport_hint: Option<TorBridgeTransport>,
    ) -> Result<TorBridgeTransport, String> {
        let (transport, attempt) = match &self.state {
            BridgeDiscoveryState::CensoredFallback { .. }
            | BridgeDiscoveryState::Idle
            | BridgeDiscoveryState::Failed { .. } => {
                let tp = transport_hint
                    .or_else(|| self.preferred_transports.first().copied())
                    .unwrap_or(TorBridgeTransport::WebTunnel);
                (tp, 1)
            }
            BridgeDiscoveryState::FetchingBridges { transport, attempt } => {
                let next_tp = transport_hint.unwrap_or_else(|| {
                    let pos = self
                        .preferred_transports
                        .iter()
                        .position(|t| t == transport)
                        .unwrap_or(0);
                    self.preferred_transports[(pos + 1) % self.preferred_transports.len()]
                });
                (next_tp, attempt.saturating_add(1))
            }
            BridgeDiscoveryState::ProbingDirect { .. } => {
                return Err("cannot fetch bridges while direct probe is still running".into());
            }
            BridgeDiscoveryState::DirectConnected => {
                return Err("direct Tor connection already succeeded".into());
            }
            BridgeDiscoveryState::BridgesReady { .. } => {
                let tp = transport_hint
                    .or_else(|| self.preferred_transports.first().copied())
                    .unwrap_or(TorBridgeTransport::WebTunnel);
                (tp, 1)
            }
        };

        self.state = BridgeDiscoveryState::FetchingBridges { transport, attempt };
        Ok(transport)
    }

    /// Validates, classifies, deduplicates, and caches discovered bridge lines, transitioning to
    /// `BridgesReady` (or `Failed` if no valid bridge lines were supplied).
    pub fn install_discovered_bridges(
        &mut self,
        raw_lines: &[String],
        now_ms: u64,
    ) -> Result<Vec<CachedBridgeRecord>, String> {
        let mut installed = Vec::new();
        let mut seen = Vec::new();
        for raw in raw_lines {
            if let Ok((canonical, transport)) = classify_bridge_transport(raw) {
                if !seen.contains(&canonical) {
                    seen.push(canonical.clone());
                    installed.push(CachedBridgeRecord {
                        line: canonical,
                        transport,
                        added_at_ms: now_ms,
                        last_success_ms: None,
                    });
                    if installed.len() >= MAX_CACHED_BRIDGES {
                        break;
                    }
                }
            }
        }

        if installed.is_empty() {
            self.state = BridgeDiscoveryState::Failed {
                error: "no valid Tor bridge lines discovered".into(),
            };
            return Err("no valid Tor bridge lines discovered".into());
        }

        let active_transport = installed[0].transport;
        let bridge_count = installed.len();
        self.cached_bridges = installed.clone();
        self.cache_updated_at_ms = now_ms;
        self.state = BridgeDiscoveryState::BridgesReady {
            active_transport,
            bridge_count,
        };
        Ok(installed)
    }

    /// Records a successful connection using `line` so cached bridge freshness is preserved.
    pub fn mark_bridge_success(&mut self, line: &str, now_ms: u64) -> bool {
        let Ok((canonical, _)) = classify_bridge_transport(line) else {
            return false;
        };
        if let Some(rec) = self.cached_bridges.iter_mut().find(|b| b.line == canonical) {
            rec.last_success_ms = Some(now_ms);
            self.cache_updated_at_ms = now_ms;
            true
        } else {
            false
        }
    }

    /// Serializes the validated local bridge cache into a versioned JSON envelope.
    pub fn serialize_cache(&self, now_ms: u64) -> Result<String, String> {
        let updated_at_ms = if self.cache_updated_at_ms > 0 {
            self.cache_updated_at_ms
        } else {
            now_ms
        };
        let envelope = TorBridgeCacheEnvelope {
            version: BRIDGE_CACHE_VERSION,
            updated_at_ms,
            expires_at_ms: updated_at_ms.saturating_add(self.cache_ttl_ms),
            bridges: self.cached_bridges.clone(),
        };
        serde_json::to_string_pretty(&envelope)
            .map_err(|e| format!("failed to serialize Tor bridge cache: {e}"))
    }

    /// Parses, validates, and loads a serialized local bridge cache envelope.
    /// Rejects unsupported schema versions, expired caches, malformed bridge lines, and
    /// transport classification mismatches.
    pub fn load_and_validate_cache(
        &mut self,
        json_raw: &str,
        now_ms: u64,
    ) -> Result<usize, String> {
        let envelope: TorBridgeCacheEnvelope = serde_json::from_str(json_raw)
            .map_err(|e| format!("invalid Tor bridge cache JSON: {e}"))?;
        if envelope.version != BRIDGE_CACHE_VERSION {
            return Err(format!(
                "unsupported Tor bridge cache version {}",
                envelope.version
            ));
        }
        if envelope.updated_at_ms > envelope.expires_at_ms {
            return Err("invalid Tor bridge cache timestamps".into());
        }
        if envelope.expires_at_ms <= now_ms {
            return Err("Tor bridge cache has expired".into());
        }

        let mut validated = Vec::new();
        let mut seen = Vec::new();
        for rec in envelope.bridges {
            let (canonical, classified) = classify_bridge_transport(&rec.line)?;
            if classified != rec.transport {
                return Err(format!(
                    "bridge transport mismatch for '{}': declared {:?}, classified {:?}",
                    canonical, rec.transport, classified
                ));
            }
            if !seen.contains(&canonical) {
                seen.push(canonical.clone());
                validated.push(CachedBridgeRecord {
                    line: canonical,
                    transport: classified,
                    added_at_ms: rec.added_at_ms,
                    last_success_ms: rec.last_success_ms,
                });
                if validated.len() >= MAX_CACHED_BRIDGES {
                    break;
                }
            }
        }

        if validated.is_empty() {
            return Err("Tor bridge cache contains no valid bridges".into());
        }

        let active_transport = validated[0].transport;
        let count = validated.len();
        self.cached_bridges = validated;
        self.cache_updated_at_ms = envelope.updated_at_ms;
        self.state = BridgeDiscoveryState::BridgesReady {
            active_transport,
            bridge_count: count,
        };
        Ok(count)
    }

    pub fn save_cache_to_path(&self, path: &Path, now_ms: u64) -> Result<(), String> {
        let payload = self.serialize_cache(now_ms)?;
        aether_core::storage::write_bytes_atomic(path, payload.as_bytes())
            .map_err(|e| format!("failed to persist Tor bridge cache: {e}"))
    }

    pub fn load_cache_from_path(&mut self, path: &Path, now_ms: u64) -> Result<usize, String> {
        use std::io::Read;
        let file = std::fs::File::open(path)
            .map_err(|e| format!("failed to read Tor bridge cache: {e}"))?;
        let mut bytes = Vec::new();
        file.take(MAX_BRIDGE_CACHE_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("failed to read Tor bridge cache: {e}"))?;
        if (bytes.len() as u64) > MAX_BRIDGE_CACHE_FILE_BYTES {
            return Err(format!(
                "Tor bridge cache exceeds {MAX_BRIDGE_CACHE_FILE_BYTES} byte limit"
            ));
        }
        let raw = String::from_utf8(bytes)
            .map_err(|_| "Tor bridge cache is not valid UTF-8".to_string())?;
        self.load_and_validate_cache(&raw, now_ms)
    }
}
