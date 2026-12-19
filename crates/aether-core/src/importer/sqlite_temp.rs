use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(super) const MAX_SQLITE_DB_BYTES: u64 = 256 * 1024 * 1024;

// ============================================================================
// Pure-Rust, zero-dependency, bounds-checked SQLite3 read-only table scanner
// ============================================================================

pub(super) struct TempDbCopy {
    pub(super) dir: PathBuf,
    pub(super) path: PathBuf,
    pub(super) wal_path: Option<PathBuf>,
    pub(super) shm_path: Option<PathBuf>,
}

pub(super) fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

pub(super) fn copy_file_shared(source: &Path, dest: &Path) -> std::io::Result<u64> {
    #[cfg(windows)]
    let mut src = {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE avoids ERROR_SHARING_VIOLATION
        // when Chromium or Firefox holds the SQLite database open.
        const FILE_SHARE_ALL: u32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_ALL)
            .open(source)?
    };
    #[cfg(not(windows))]
    let mut src = fs::File::open(source)?;

    let mut dst_opts = fs::OpenOptions::new();
    dst_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        dst_opts.mode(0o600);
    }
    let mut dst = dst_opts.open(dest)?;
    match std::io::copy(&mut src, &mut dst) {
        Ok(n) => Ok(n),
        Err(err) => {
            drop(dst);
            let _ = fs::remove_file(dest);
            Err(err)
        }
    }
}

impl TempDbCopy {
    pub(super) fn copy_from(source: &Path) -> Result<Self, String> {
        Self::copy_from_bounded(source, MAX_SQLITE_DB_BYTES)
    }

    pub(super) fn copy_from_bounded(source: &Path, max_bytes: u64) -> Result<Self, String> {
        let meta = fs::metadata(source)
            .map_err(|e| format!("Could not stat SQLite database {}: {e}", source.display()))?;
        if meta.len() > max_bytes {
            return Err(format!(
                "SQLite database {} exceeds maximum allowed import size ({max_bytes} bytes)",
                source.display()
            ));
        }

        let temp_dir =
            std::env::temp_dir().join(format!("aether-sqlite-import-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).map_err(|e| {
            format!(
                "Could not create temp directory for SQLite database {}: {e}",
                source.display()
            )
        })?;
        let file_name = source
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("db.sqlite");
        let temp_path = temp_dir.join(file_name);
        if let Err(e) = copy_file_shared(source, &temp_path) {
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(format!(
                "Could not copy SQLite database {}: {e}",
                source.display()
            ));
        }

        let src_wal = sidecar_path(source, "-wal");
        let wal_path = if src_wal.is_file() {
            let wal_ok = fs::metadata(&src_wal)
                .map(|m| m.len() <= max_bytes)
                .unwrap_or(false);
            if wal_ok {
                let dst_wal = sidecar_path(&temp_path, "-wal");
                match copy_file_shared(&src_wal, &dst_wal) {
                    Ok(_) => Some(dst_wal),
                    Err(_) => {
                        let _ = fs::remove_file(&dst_wal);
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        let src_shm = sidecar_path(source, "-shm");
        let shm_path = if src_shm.is_file() {
            let shm_ok = fs::metadata(&src_shm)
                .map(|m| m.len() <= max_bytes)
                .unwrap_or(false);
            if shm_ok {
                let dst_shm = sidecar_path(&temp_path, "-shm");
                match copy_file_shared(&src_shm, &dst_shm) {
                    Ok(_) => Some(dst_shm),
                    Err(_) => {
                        let _ = fs::remove_file(&dst_shm);
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        Ok(Self {
            dir: temp_dir,
            path: temp_path,
            wal_path,
            shm_path,
        })
    }
}

impl Drop for TempDbCopy {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        if let Some(ref wal) = self.wal_path {
            let _ = fs::remove_file(wal);
        }
        if let Some(ref shm) = self.shm_path {
            let _ = fs::remove_file(shm);
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn wal_checksum(data: &[u8], big_endian_words: bool, init: (u32, u32)) -> (u32, u32) {
    let (mut s0, mut s1) = init;
    let (chunks, _) = data.as_chunks::<8>();
    for chunk in chunks {
        let w0 = if big_endian_words {
            u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        } else {
            u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        };
        let w1 = if big_endian_words {
            u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]])
        } else {
            u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]])
        };
        s0 = s0.wrapping_add(w0).wrapping_add(s1);
        s1 = s1.wrapping_add(w1).wrapping_add(s0);
    }
    (s0, s1)
}

pub(super) fn apply_sqlite_wal(db: &mut Vec<u8>, wal: &[u8]) {
    if wal.len() < 32 {
        return;
    }
    let magic = u32::from_be_bytes([wal[0], wal[1], wal[2], wal[3]]);
    let big_endian_words = match magic {
        0x377f_0682 => false,
        0x377f_0683 => true,
        _ => return,
    };
    let page_size = u32::from_be_bytes([wal[8], wal[9], wal[10], wal[11]]) as usize;
    if !(512..=65_536).contains(&page_size) || !page_size.is_power_of_two() {
        return;
    }
    let salt1 = &wal[16..20];
    let salt2 = &wal[20..24];
    let hdr_s0 = u32::from_be_bytes([wal[24], wal[25], wal[26], wal[27]]);
    let hdr_s1 = u32::from_be_bytes([wal[28], wal[29], wal[30], wal[31]]);
    let mut running = wal_checksum(&wal[..24], big_endian_words, (0, 0));
    if running != (hdr_s0, hdr_s1) {
        return;
    }

    let frame_size = 24 + page_size;
    let mut pos = 32usize;
    let mut pending: Vec<(u32, &[u8])> = Vec::new();
    while pos + frame_size <= wal.len() {
        let hdr = &wal[pos..pos + 24];
        let page_data = &wal[pos + 24..pos + frame_size];
        if &hdr[8..12] != salt1 || &hdr[12..16] != salt2 {
            break;
        }
        let s0 = u32::from_be_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]);
        let s1 = u32::from_be_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]);
        let c1 = wal_checksum(&hdr[..8], big_endian_words, running);
        let c2 = wal_checksum(page_data, big_endian_words, c1);
        if c2 != (s0, s1) {
            break;
        }
        running = c2;

        let page_num = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let commit_pages = u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        if page_num == 0 {
            break;
        }
        pending.push((page_num, page_data));
        if commit_pages > 0 {
            let min_len = (commit_pages as usize).saturating_mul(page_size);
            if min_len <= 256 * 1024 * 1024 && db.len() < min_len {
                db.resize(min_len, 0);
            }
            for (pg, bytes) in pending.drain(..) {
                let start = (pg as usize - 1).saturating_mul(page_size);
                let end = start.saturating_add(page_size);
                if end > db.len() && end <= 256 * 1024 * 1024 {
                    db.resize(end, 0);
                }
                if end <= db.len() {
                    db[start..end].copy_from_slice(bytes);
                }
            }
        }
        pos += frame_size;
    }
}
