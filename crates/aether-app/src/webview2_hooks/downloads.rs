use crate::limiter;
use std::path::{Path, PathBuf};

/// Live download settings shared with `DownloadStarting` handlers so runtime changes to
/// `downloadDirectory` and `askWhereToSave` take effect immediately on all existing tabs.
#[derive(Debug, Clone)]
pub struct DownloadSettings {
    pub download_dir: PathBuf,
    pub ask_where_to_save: bool,
}

const DANGEROUS_EXTENSIONS: &[&str] = &[
    ".exe",
    ".msi",
    ".msix",
    ".appx",
    ".appxbundle",
    ".msixbundle",
    ".msc",
    ".bat",
    ".cmd",
    ".ps1",
    ".vbs",
    ".vbe",
    ".js",
    ".jse",
    ".wsf",
    ".wsh",
    ".scr",
    ".pif",
    ".com",
    ".cpl",
    ".hta",
    ".jar",
    ".reg",
    ".dll",
    ".sys",
    ".iso",
    ".img",
    ".vhd",
    ".vhdx",
    ".lnk",
    ".url",
    ".chm",
    ".scf",
    ".svg",
    ".svgz",
    ".html",
    ".htm",
    ".xhtml",
    ".mht",
    ".mhtml",
    ".sh",
    ".appref-ms",
    ".diagcab",
    ".settingcontent-ms",
    ".library-ms",
    ".searchconnector-ms",
    ".sct",
    ".docm",
    ".xlsm",
    ".pptm",
    ".py",
    ".pyw",
];

/// Validates that a download URL uses a safe web-origin or in-memory scheme
/// (`https://`, `http://`, `blob:`, `data:`), rejecting local/OS protocol handlers
/// (`file://`, `javascript:`, `vbscript:`, `ms-msdt:`, `search-ms:`, `smb:`, etc.).
pub fn is_allowed_download_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b.is_ascii_control()) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    match parsed.scheme() {
        "https" | "http" => parsed.has_host(),
        "blob" => {
            let inner = parsed.path().trim().to_ascii_lowercase();
            !inner.is_empty()
                && (inner.starts_with("https://")
                    || inner.starts_with("http://")
                    || inner.starts_with("null/"))
        }
        "data" => !parsed.path().trim().is_empty(),
        _ => false,
    }
}

pub fn inspect_download_safety(filename: &str) -> (bool, Option<String>) {
    let lower = filename.trim().to_ascii_lowercase();
    for ext in DANGEROUS_EXTENSIONS {
        if lower.ends_with(ext) {
            let parts: Vec<&str> = lower.split('.').collect();
            if parts.len() >= 3 {
                return (true, Some(format!("Suspicious double extension ({ext})")));
            }
            return (
                true,
                Some(format!("Executable or script file type ({ext})")),
            );
        }
    }
    (false, None)
}

pub fn compute_file_sha256(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn resolve_unique_download_path(dir: &Path, filename: &str) -> PathBuf {
    let safe_name = limiter::sanitize_filename(filename);
    let stem = Path::new(&safe_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = Path::new(&safe_name)
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();

    let candidate = dir.join(&safe_name);
    if !candidate.exists() {
        return candidate;
    }
    let existing_lower: std::collections::HashSet<String> = std::fs::read_dir(dir)
        .ok()
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    for counter in 1u32..=1000 {
        let name = format!("{stem} ({counter}){ext}");
        if !existing_lower.contains(&name.to_ascii_lowercase()) {
            return dir.join(name);
        }
    }
    dir.join(format!(
        "{stem}-{}{ext}",
        &uuid::Uuid::new_v4().to_string()[..8]
    ))
}

pub(crate) const DOWNLOAD_PROGRESS_EMIT_INTERVAL_MS: u64 = 150;

pub(crate) fn should_emit_download_progress(
    elapsed_ms: u64,
    received_bytes: u64,
    total_bytes: u64,
    state_changed: bool,
) -> bool {
    state_changed
        || (total_bytes > 0 && received_bytes >= total_bytes)
        || elapsed_ms >= DOWNLOAD_PROGRESS_EMIT_INTERVAL_MS
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use crate::events::UserEvent;
    use aether_core::models::{now_millis, DownloadItem};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tao::event_loop::EventLoopProxy;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Deferral,
        ICoreWebView2DownloadOperation, ICoreWebView2DownloadStartingEventArgs, ICoreWebView2_4,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
        COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
    };
    use webview2_com::{
        take_pwstr, BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
        StateChangedEventHandler,
    };
    use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
        FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, IsWindow, GA_ROOT};

    struct PendingSaveAsDownload {
        args: ICoreWebView2DownloadStartingEventArgs,
        op: ICoreWebView2DownloadOperation,
        deferral: Option<ICoreWebView2Deferral>,
        dl_url: String,
        mime_type: String,
        default_filename: String,
        tab_id: String,
        is_private: bool,
        proxy: EventLoopProxy<UserEvent>,
    }

    thread_local! {
        static DOWNLOAD_OPS: RefCell<HashMap<String, ICoreWebView2DownloadOperation>> = RefCell::new(HashMap::new());
        static PENDING_SAVE_AS: RefCell<HashMap<String, PendingSaveAsDownload>> = RefCell::new(HashMap::new());
    }

    pub fn pause_download(id: &str) -> bool {
        let op = DOWNLOAD_OPS.with(|map| map.borrow().get(id).cloned());
        if let Some(op) = op {
            // SAFETY: `op` is a live `ICoreWebView2DownloadOperation` stored thread-locally on the UI STA thread.
            unsafe { op.Pause().is_ok() }
        } else {
            false
        }
    }

    pub fn resume_download(id: &str) -> bool {
        let op = DOWNLOAD_OPS.with(|map| map.borrow().get(id).cloned());
        if let Some(op) = op {
            // SAFETY: `op` is a live `ICoreWebView2DownloadOperation` stored thread-locally on the UI STA thread.
            unsafe { op.Resume().is_ok() }
        } else {
            false
        }
    }

    pub fn cancel_download(id: &str) -> bool {
        let op = DOWNLOAD_OPS.with(|map| map.borrow_mut().remove(id));
        if let Some(op) = op {
            // SAFETY: `op` is a live `ICoreWebView2DownloadOperation` stored thread-locally on the UI STA thread.
            unsafe { op.Cancel().is_ok() }
        } else {
            false
        }
    }

    pub fn cancel_pending_save_as_for_tab(tab_id: &str) {
        PENDING_SAVE_AS.with(|map| {
            let mut m = map.borrow_mut();
            let keys: Vec<String> = m
                .iter()
                .filter(|(_, p)| p.tab_id == tab_id)
                .map(|(k, _)| k.clone())
                .collect();
            for k in keys {
                if let Some(p) = m.remove(&k) {
                    // SAFETY: Cancels and completes a deferred Save-As download COM object on the UI STA thread.
                    unsafe {
                        let _ = p.args.SetCancel(true);
                        if let Some(def) = p.deferral {
                            let _ = def.Complete();
                        }
                    }
                }
            }
        });
    }

    pub fn cancel_all_downloads() {
        DOWNLOAD_OPS.with(|map| {
            let ops: Vec<ICoreWebView2DownloadOperation> =
                map.borrow_mut().drain().map(|(_, op)| op).collect();
            for op in ops {
                // SAFETY: Cancels a live thread-local `ICoreWebView2DownloadOperation` on the UI STA thread.
                unsafe {
                    let _ = op.Cancel();
                }
            }
        });
        PENDING_SAVE_AS.with(|map| {
            let pending: Vec<PendingSaveAsDownload> =
                map.borrow_mut().drain().map(|(_, p)| p).collect();
            for p in pending {
                // SAFETY: Cancels and completes a deferred Save-As download COM object on the UI STA thread.
                unsafe {
                    let _ = p.args.SetCancel(true);
                    if let Some(def) = p.deferral {
                        let _ = def.Complete();
                    }
                }
            }
        });
    }

    /// Opens a native Win32 folder picker owned by an optional parent HWND (safe on a dedicated STA thread).
    pub fn pick_folder_dialog_with_owner(
        initial_dir: Option<&str>,
        owner_hwnd_raw: Option<isize>,
    ) -> Option<String> {
        // SAFETY: Initializes STA COM on the caller thread, creates and displays `IFileOpenDialog`,
        // frees the `CoTaskMemAlloc`-allocated display name, and balances `CoUninitialize`.
        unsafe {
            let coinit_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let should_uninit = coinit_hr.is_ok();

            let result = (|| -> Option<String> {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
                let opts = dialog.GetOptions().ok()?;
                dialog
                    .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)
                    .ok()?;
                let title = crate::app_runtime::current_global_locale().select_download_folder;
                let title_h = HSTRING::from(title);
                let _ = dialog.SetTitle(&title_h);

                if let Some(dir) = initial_dir.map(str::trim).filter(|s| !s.is_empty()) {
                    let dir_h = HSTRING::from(dir);
                    if let Ok(folder_item) =
                        SHCreateItemFromParsingName::<_, _, IShellItem>(&dir_h, None)
                    {
                        let _ = dialog.SetFolder(&folder_item);
                    }
                }

                let owner = owner_hwnd_raw
                    .filter(|&raw| raw != 0)
                    .map(|raw| HWND(raw as *mut _))
                    .unwrap_or_default();
                let owner_opt = if owner.is_invalid() {
                    None
                } else {
                    Some(owner)
                };
                dialog.Show(owner_opt).ok()?;

                let item = dialog.GetResult().ok()?;
                let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                let path = if pwstr.is_null() {
                    None
                } else {
                    pwstr.to_string().ok()
                };
                CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
                path.filter(|s| !s.trim().is_empty())
            })();

            if should_uninit {
                CoUninitialize();
            }
            result
        }
    }

    struct ComStaGuard(bool);

    impl ComStaGuard {
        fn enter() -> Self {
            // SAFETY: Initializes STA COM on the worker thread; `Drop` balances with `CoUninitialize`.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.is_ok())
        }
    }

    impl Drop for ComStaGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Matches the successful `CoInitializeEx` call in `ComStaGuard::enter`.
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    fn prompt_save_as_dialog(
        hwnd_owner: HWND,
        initial_dir: &Path,
        suggested_filename: &str,
    ) -> Option<PathBuf> {
        let mut file_buf: Vec<u16> = suggested_filename.encode_utf16().collect();
        file_buf.truncate(4095);
        file_buf.resize(4096, 0);

        let dir_str = initial_dir.to_string_lossy();
        let mut dir_wide: Vec<u16> = dir_str.encode_utf16().collect();
        dir_wide.push(0);

        let filter_wide: Vec<u16> = "All Files (*.*)\0*.*\0\0".encode_utf16().collect();

        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: hwnd_owner,
            lpstrFilter: PCWSTR(filter_wide.as_ptr()),
            nFilterIndex: 1,
            lpstrFile: PWSTR(file_buf.as_mut_ptr()),
            nMaxFile: file_buf.len() as u32,
            lpstrInitialDir: PCWSTR(dir_wide.as_ptr()),
            Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
            ..Default::default()
        };

        // SAFETY: `ofn` holds valid null-terminated UTF-16 buffers pinned for the modal dialog call.
        let ok = unsafe { GetSaveFileNameW(&mut ofn).as_bool() };
        if !ok {
            return None;
        }
        let end = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        let chosen = String::from_utf16_lossy(&file_buf[..end]);
        if chosen.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(chosen))
        }
    }

    #[cfg(target_os = "windows")]
    fn verify_motw_present(path: &Path) -> bool {
        let mut ads_path = std::ffi::OsString::from(path.as_os_str());
        ads_path.push(":Zone.Identifier");
        std::fs::read_to_string(&ads_path)
            .map(|body| body.contains("ZoneId=3"))
            .unwrap_or(false)
    }

    fn apply_motw_sync_and_flag(item: &mut DownloadItem, path: &Path, url: &str) {
        limiter::write_motw(path, url);
        #[cfg(target_os = "windows")]
        if !verify_motw_present(path) {
            eprintln!(
                "[aether-webview2] MOTW verification failed for {}",
                path.display()
            );
            item.is_dangerous = true;
            item.danger_reason = Some(match item.danger_reason.take() {
                Some(existing) => format!("{existing}; Mark-of-the-Web verification failed"),
                None => "Mark-of-the-Web verification failed".to_string(),
            });
        }
    }
    /// Attaches the WebView2 `DownloadStarting` handler to `core`.
    ///
    /// # Safety
    /// Must be called on the UI STA thread owning `core` and `controller`.
    pub(in crate::webview2_hooks) unsafe fn attach_download_handler(
        core: &ICoreWebView2,
        controller: ICoreWebView2Controller,
        tab_id: String,
        is_private: bool,
        download_settings: Arc<Mutex<DownloadSettings>>,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        if let Ok(core4) = core.cast::<ICoreWebView2_4>() {
            let dl_handler = DownloadStartingEventHandler::create(Box::new(
                move |_sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let Ok(op) = args.DownloadOperation() else {
                        return Ok(());
                    };

                    let _ = args.SetHandled(true);

                    let mut url_raw = PWSTR::null();
                    let dl_url = if op.Uri(&mut url_raw).is_ok() {
                        take_pwstr(url_raw)
                    } else {
                        String::new()
                    };
                    if !is_allowed_download_url(&dl_url) {
                        let _ = args.SetCancel(true);
                        return Ok(());
                    }
                    let mut mime_raw = PWSTR::null();
                    let mime_type = if op.MimeType(&mut mime_raw).is_ok() {
                        take_pwstr(mime_raw)
                    } else {
                        "application/octet-stream".into()
                    };
                    let mut default_path_raw = PWSTR::null();
                    let default_path = if args.ResultFilePath(&mut default_path_raw).is_ok() {
                        take_pwstr(default_path_raw)
                    } else {
                        String::new()
                    };

                    let raw_filename = Path::new(&default_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("download.bin");
                    let filename = limiter::sanitize_filename(raw_filename);

                    let (live_dir, ask_where_to_save) = download_settings
                        .lock()
                        .map(|g| (g.download_dir.clone(), g.ask_where_to_save))
                        .unwrap_or_else(|_| {
                            (
                                dirs::download_dir().unwrap_or_else(|| PathBuf::from(".")),
                                false,
                            )
                        });

                    {
                        static ENSURED_DIRS: std::sync::OnceLock<
                            std::sync::Mutex<std::collections::HashSet<PathBuf>>,
                        > = std::sync::OnceLock::new();
                        let cache = ENSURED_DIRS.get_or_init(|| {
                            std::sync::Mutex::new(std::collections::HashSet::new())
                        });
                        let need_create = !live_dir.is_dir()
                            || cache
                                .lock()
                                .map(|mut g| g.insert(live_dir.clone()))
                                .unwrap_or(true);
                        if need_create {
                            if let Err(err) = std::fs::create_dir_all(&live_dir) {
                                eprintln!(
                                    "[aether-webview2] failed to create download directory {}: {err}",
                                    live_dir.display()
                                );
                            }
                        }
                    }
                    if ask_where_to_save {
                        let deferral = args.GetDeferral().ok();
                        let request_id = uuid::Uuid::new_v4().to_string();
                        PENDING_SAVE_AS.with(|m| {
                            m.borrow_mut().insert(
                                request_id.clone(),
                                PendingSaveAsDownload {
                                    args: args.clone(),
                                    op: op.clone(),
                                    deferral,
                                    dl_url,
                                    mime_type,
                                    default_filename: filename.clone(),
                                    tab_id: tab_id.clone(),
                                    is_private,
                                    proxy: proxy.clone(),
                                },
                            );
                        });
                        let owner_hwnd_raw: isize = {
                            let mut child_hwnd = HWND::default();
                            if controller.ParentWindow(&mut child_hwnd).is_ok()
                                && !child_hwnd.is_invalid()
                            {
                                let root = GetAncestor(child_hwnd, GA_ROOT);
                                if !root.is_invalid() {
                                    root.0 as isize
                                } else {
                                    child_hwnd.0 as isize
                                }
                            } else {
                                0
                            }
                        };
                        let proxy_thread = proxy.clone();
                        std::thread::spawn(move || {
                            let _com_guard = ComStaGuard::enter();
                            let owner_hwnd = if owner_hwnd_raw != 0 {
                                let candidate = HWND(owner_hwnd_raw as *mut core::ffi::c_void);
                                // SAFETY: `IsWindow` safely validates whether a raw HWND handle is still live.
                                if unsafe { !IsWindow(Some(candidate)).as_bool() } {
                                    let _ =
                                        proxy_thread.send_event(UserEvent::DownloadSaveAsChosen {
                                            request_id,
                                            chosen: None,
                                        });
                                    return;
                                }
                                candidate
                            } else {
                                HWND::default()
                            };
                            let chosen = prompt_save_as_dialog(owner_hwnd, &live_dir, &filename);
                            let _ = proxy_thread
                                .send_event(UserEvent::DownloadSaveAsChosen { request_id, chosen });
                        });
                        return Ok(());
                    }

                    let target_path = resolve_unique_download_path(&live_dir, &filename);
                    let target_h = HSTRING::from(target_path.to_string_lossy().as_ref());
                    if let Err(err) = args.SetResultFilePath(&target_h) {
                        eprintln!(
                            "[aether-webview2] SetResultFilePath failed for {}: {err}",
                            target_path.display()
                        );
                    }
                    start_tracked_download(
                        &op,
                        dl_url,
                        mime_type,
                        filename,
                        target_path,
                        tab_id.clone(),
                        is_private,
                        &proxy,
                    );

                    Ok(())
                },
            ));
            let mut token = 0i64;
            if let Err(err) = core4.add_DownloadStarting(&dl_handler, &mut token) {
                eprintln!("[aether-webview2] add_DownloadStarting failed: {err}");
            }
        }
    }

    pub fn complete_save_as_download(request_id: &str, chosen: Option<PathBuf>) {
        let Some(pending) = PENDING_SAVE_AS.with(|m| m.borrow_mut().remove(request_id)) else {
            return;
        };
        // SAFETY: Completes a deferred WebView2 `DownloadStarting` COM object on the UI STA thread.
        unsafe {
            if let Some(chosen_path) = chosen {
                if let Some(parent) = chosen_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let filename = chosen_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(limiter::sanitize_filename)
                    .unwrap_or(pending.default_filename);
                let target_h = HSTRING::from(chosen_path.to_string_lossy().as_ref());
                if let Err(err) = pending.args.SetResultFilePath(&target_h) {
                    eprintln!(
                        "[aether-webview2] Save-As SetResultFilePath failed for {}: {err}",
                        chosen_path.display()
                    );
                }
                start_tracked_download(
                    &pending.op,
                    pending.dl_url,
                    pending.mime_type,
                    filename,
                    chosen_path,
                    pending.tab_id,
                    pending.is_private,
                    &pending.proxy,
                );
            } else {
                let _ = pending.args.SetCancel(true);
            }
            if let Some(def) = pending.deferral {
                let _ = def.Complete();
            }
        }
    }

    /// Subscribes to progress/state events on a live download operation.
    ///
    /// # Safety
    /// Must be called on the UI STA thread owning `op`.
    #[allow(clippy::too_many_arguments)]
    unsafe fn start_tracked_download(
        op: &ICoreWebView2DownloadOperation,
        dl_url: String,
        mime_type: String,
        filename: String,
        target_path: PathBuf,
        tab_id: String,
        is_private: bool,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        let mut total_bytes = 0i64;
        let _ = op.TotalBytesToReceive(&mut total_bytes);
        let (is_dangerous, danger_reason) = inspect_download_safety(&filename);

        let id = uuid::Uuid::new_v4().to_string();
        let item = Arc::new(Mutex::new(DownloadItem {
            id: id.clone(),
            filename,
            url: dl_url,
            save_path: target_path.to_string_lossy().to_string(),
            mime_type,
            total_bytes: total_bytes.max(0) as u64,
            received_bytes: 0,
            speed_bytes_per_sec: 0,
            state: "progressing".into(),
            started_at: now_millis(),
            completed_at: None,
            sha256: None,
            is_dangerous,
            danger_reason,
        }));

        DOWNLOAD_OPS.with(|m| {
            m.borrow_mut().insert(id.clone(), op.clone());
        });
        if let Ok(g) = item.lock() {
            let _ = proxy.send_event(UserEvent::DownloadUpdated {
                item: g.clone(),
                tab_id: tab_id.clone(),
                is_private,
            });
        }

        let item_bytes = item.clone();
        let proxy_bytes = proxy.clone();
        let tab_id_bytes = tab_id.clone();
        let last_sample = Arc::new(Mutex::new((
            0u64,
            std::time::Instant::now(),
            std::time::Instant::now(),
        )));
        let bytes_handler = BytesReceivedChangedEventHandler::create(Box::new(move |op_opt, _| {
            if let Some(op) = op_opt {
                let mut rec = 0i64;
                let mut tot = 0i64;
                let _ = op.BytesReceived(&mut rec);
                let _ = op.TotalBytesToReceive(&mut tot);
                let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                let _ = op.State(&mut st);
                let rec_u = rec.max(0) as u64;
                let state_changed = st != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                let now_inst = std::time::Instant::now();
                if let Ok(mut g) = item_bytes.lock() {
                    if g.state != "progressing" {
                        return Ok(());
                    }
                    let total_u = if tot > 0 { tot as u64 } else { g.total_bytes };
                    let speed_opt = last_sample.lock().ok().and_then(|mut s| {
                        let elapsed_ms = now_inst.saturating_duration_since(s.2).as_millis() as u64;
                        if !should_emit_download_progress(elapsed_ms, rec_u, total_u, state_changed)
                        {
                            return None;
                        }
                        let dt = now_inst
                            .saturating_duration_since(s.1)
                            .as_secs_f64()
                            .max(0.1);
                        let spd = (rec_u.saturating_sub(s.0) as f64 / dt) as u64;
                        *s = (rec_u, now_inst, now_inst);
                        Some(spd)
                    });
                    let Some(speed) = speed_opt else {
                        return Ok(());
                    };
                    g.received_bytes = rec_u;
                    if tot > 0 {
                        g.total_bytes = tot as u64;
                    }
                    g.speed_bytes_per_sec = speed;
                    let _ = proxy_bytes.send_event(UserEvent::DownloadUpdated {
                        item: g.clone(),
                        tab_id: tab_id_bytes.clone(),
                        is_private,
                    });
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        if let Err(err) = op.add_BytesReceivedChanged(&bytes_handler, &mut token) {
            eprintln!("[aether-webview2] add_BytesReceivedChanged failed: {err}");
        }

        let item_state = item.clone();
        let proxy_state = proxy.clone();
        let id_state = id.clone();
        let tab_id_state = tab_id.clone();
        let state_handler = StateChangedEventHandler::create(Box::new(move |op_opt, _| {
            if let Some(op) = op_opt {
                let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                let _ = op.State(&mut st);
                let mut rec = 0i64;
                let _ = op.BytesReceived(&mut rec);
                if let Ok(mut g) = item_state.lock() {
                    g.received_bytes = rec.max(0) as u64;
                    g.speed_bytes_per_sec = 0;
                    if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                        g.state = "completed".into();
                        g.completed_at = Some(now_millis());
                        let path_for_hash = PathBuf::from(&g.save_path);
                        let url_for_motw = g.url.clone();
                        // Apply and verify Zone.Identifier MOTW synchronously before marking the
                        // download completed/openable so there is zero async TOCTOU window.
                        apply_motw_sync_and_flag(&mut g, &path_for_hash, &url_for_motw);
                        let snapshot = g.clone();
                        let proxy_hash = proxy_state.clone();
                        let tab_id_hash = tab_id_state.clone();
                        DOWNLOAD_OPS.with(|m| {
                            m.borrow_mut().remove(&id_state);
                        });
                        let _ = proxy_hash.send_event(UserEvent::DownloadUpdated {
                            item: snapshot.clone(),
                            tab_id: tab_id_hash.clone(),
                            is_private,
                        });
                        crate::webview2_hooks::capture::spawn_bg_task(move || {
                            let mut done_item = snapshot;
                            done_item.sha256 = compute_file_sha256(&path_for_hash);
                            let _ = proxy_hash.send_event(UserEvent::DownloadUpdated {
                                item: done_item,
                                tab_id: tab_id_hash,
                                is_private,
                            });
                        });
                    } else {
                        if st == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                            g.state = "progressing".into();
                            g.completed_at = None;
                        } else if st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                            let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON(0);
                            let _ = op.InterruptReason(&mut reason);
                            if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
                                g.state = "paused".into();
                            } else {
                                g.state = if reason
                                    == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
                                {
                                    "cancelled".into()
                                } else {
                                    "interrupted".into()
                                };
                                g.completed_at = Some(now_millis());
                                DOWNLOAD_OPS.with(|m| {
                                    m.borrow_mut().remove(&id_state);
                                });
                            }
                        }
                        let _ = proxy_state.send_event(UserEvent::DownloadUpdated {
                            item: g.clone(),
                            tab_id: tab_id_state.clone(),
                            is_private,
                        });
                    }
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        if let Err(err) = op.add_StateChanged(&state_handler, &mut token) {
            eprintln!("[aether-webview2] add_StateChanged failed: {err}");
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::path::PathBuf;
    pub fn pause_download(_id: &str) -> bool {
        false
    }
    pub fn resume_download(_id: &str) -> bool {
        false
    }
    pub fn cancel_download(_id: &str) -> bool {
        false
    }
    pub fn cancel_pending_save_as_for_tab(_tab_id: &str) {}

    pub fn cancel_all_downloads() {}
    pub fn pick_folder_dialog_with_owner(
        _initial_dir: Option<&str>,
        _owner_hwnd_raw: Option<isize>,
    ) -> Option<String> {
        None
    }
    pub fn complete_save_as_download(_request_id: &str, _chosen: Option<PathBuf>) {}
}

#[cfg(target_os = "windows")]
pub(super) use imp::attach_download_handler;
pub use imp::{
    cancel_all_downloads, cancel_download, cancel_pending_save_as_for_tab,
    complete_save_as_download, pause_download, pick_folder_dialog_with_owner, resume_download,
};

#[cfg(test)]
mod tests {
    use super::{
        compute_file_sha256, inspect_download_safety, is_allowed_download_url,
        resolve_unique_download_path, should_emit_download_progress,
        DOWNLOAD_PROGRESS_EMIT_INTERVAL_MS,
    };

    #[test]
    fn inspect_download_safety_flags_newly_hardened_and_double_extensions() {
        for dangerous in [
            "installer.msix",
            "app.appx",
            "bundle.appxbundle",
            "suite.msixbundle",
            "tools.msc",
            "shortcut.url",
            "manual.chm",
            "disk.vhd",
            "disk2.vhdx",
            "explorer.scf",
            "vector.svg",
            "vector.svgz",
            "page.html",
            "page.htm",
            "page.xhtml",
            "archive.mht",
            "archive.mhtml",
            "script.jse",
            "script2.vbe",
            "  PAYLOAD.EXE  ",
        ] {
            let (is_bad, reason) = inspect_download_safety(dangerous);
            assert!(is_bad, "expected {dangerous} to be flagged dangerous");
            assert!(reason.is_some());
        }

        let (dbl, reason) = inspect_download_safety("invoice.pdf.exe");
        assert!(dbl);
        assert_eq!(
            reason.as_deref(),
            Some("Suspicious double extension (.exe)")
        );

        let (dbl_svg, reason_svg) = inspect_download_safety("photo.png.svg");
        assert!(dbl_svg);
        assert_eq!(
            reason_svg.as_deref(),
            Some("Suspicious double extension (.svg)")
        );

        assert_eq!(inspect_download_safety("report.pdf"), (false, None));
        assert_eq!(inspect_download_safety("archive.tar.gz"), (false, None));
    }

    #[test]
    fn compute_file_sha256_and_unique_download_path_handle_collisions() {
        let dir = std::env::temp_dir().join(format!("aether-dl-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let p0 = resolve_unique_download_path(&dir, "CON.tar.gz");
        assert_ne!(
            p0.file_name()
                .and_then(|s| s.to_str())
                .unwrap()
                .to_ascii_uppercase(),
            "CON.TAR.GZ"
        );

        let p1 = resolve_unique_download_path(&dir, "notes.txt");
        assert_eq!(p1.file_name().and_then(|s| s.to_str()), Some("notes.txt"));
        std::fs::write(&p1, b"abc").unwrap();
        assert_eq!(
            compute_file_sha256(&p1).as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert!(compute_file_sha256(&dir.join("missing.bin")).is_none());

        let p2 = resolve_unique_download_path(&dir, "notes.txt");
        assert_eq!(
            p2.file_name().and_then(|s| s.to_str()),
            Some("notes (1).txt")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn should_emit_download_progress_respects_throttle_completion_and_state() {
        assert!(!should_emit_download_progress(50, 512, 1024, false));
        assert!(should_emit_download_progress(
            DOWNLOAD_PROGRESS_EMIT_INTERVAL_MS,
            512,
            1024,
            false
        ));
        assert!(should_emit_download_progress(10, 1024, 1024, false));
        assert!(should_emit_download_progress(10, 0, 1024, true));
    }

    #[test]
    fn resolve_unique_download_path_is_bounded_above_1000_collisions() {
        let dir = std::env::temp_dir().join(format!("aether-dl-bound-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dup.txt"), b"0").unwrap();
        for i in 1..=1000 {
            std::fs::write(dir.join(format!("dup ({i}).txt")), b"0").unwrap();
        }
        let fallback = resolve_unique_download_path(&dir, "dup.txt");
        assert!(!fallback.exists());
        assert!(fallback
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| name.starts_with("dup-") && name.ends_with(".txt")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn is_allowed_download_url_permits_web_schemes_and_blocks_dangerous_handlers() {
        for allowed in [
            "https://example.com/archive.zip",
            "http://downloads.example.org/file.tar.gz",
            "  https://cdn.example.com/app.pdf  ",
            "blob:https://example.com/550e8400-e29b-41d4-a716-446655440000",
            "blob:http://localhost:3000/1234",
            "blob:null/1234",
            "data:text/plain;base64,SGVsbG8=",
        ] {
            assert!(
                is_allowed_download_url(allowed),
                "expected {allowed} to be allowed"
            );
        }

        for blocked in [
            "",
            "   ",
            "file:///C:/Windows/System32/cmd.exe",
            r"\\10.0.0.1\share\payload.exe",
            "javascript:alert(1)",
            "vbscript:msgbox(1)",
            "ms-msdt:/id PCWDiagnostic /skip force",
            "search-ms:query=passwords",
            "smb://192.168.1.10/share/file.exe",
            "ftp://example.com/file.bin",
            "about:blank",
            "blob:file:///C:/secret.txt",
            "blob:javascript:alert(1)",
            "data:",
            "https://",
            "https://example.com/a\nb",
        ] {
            assert!(
                !is_allowed_download_url(blocked),
                "expected {blocked} to be rejected"
            );
        }
    }
}
