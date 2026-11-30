use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_webview2_loader(dir: &Path, arch: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with("webview2-com-sys") {
                let candidate = path.join("out").join(arch).join("WebView2Loader.dll");
                if candidate.is_file() {
                    return Some(candidate);
                }
                // Check nested directories if Cargo uses hashed subdirectories
                if let Some(found) = find_loader_recursive(&path, arch) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn find_loader_recursive(dir: &Path, arch: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let is_dll = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case("WebView2Loader.dll"))
                .unwrap_or(false);
            let matches_arch = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case(arch))
                .unwrap_or(false);
            if is_dll && matches_arch {
                return Some(path);
            }
        } else if path.is_dir() {
            if let Some(found) = find_loader_recursive(&path, arch) {
                return Some(found);
            }
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/aether-icon.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let out_path = PathBuf::from(&out_dir);

    // 1. Embed Windows application icon (.ico) into aether-browser.exe via windres
    if let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") {
        let ico_path = PathBuf::from(&manifest_dir)
            .join("..")
            .join("..")
            .join("assets")
            .join("aether-icon.ico");
        if ico_path.is_file() {
            let ico_escaped = ico_path.to_string_lossy().replace('\\', "/");
            let rc_path = out_path.join("aether_icon.rc");
            let obj_path = out_path.join("aether_icon.o");
            let rc_content = format!("1 ICON \"{ico_escaped}\"\n");
            if fs::write(&rc_path, rc_content).is_ok() {
                if let Ok(status) = Command::new("windres")
                    .arg(&rc_path)
                    .arg("-O")
                    .arg("coff")
                    .arg("-o")
                    .arg(&obj_path)
                    .status()
                {
                    if status.success() && obj_path.is_file() {
                        println!("cargo:rustc-link-arg={}", obj_path.display());
                    }
                }
            }
        }
    }

    // 2. Copy WebView2Loader.dll alongside aether-browser.exe
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    // Walk up from OUT_DIR until we find the `build` directory (works on all Cargo layouts)
    let Some(build_dir) = out_path
        .ancestors()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))
    else {
        return;
    };
    let Some(profile_dir) = build_dir.parent() else {
        return;
    };

    if let Some(dll_src) = find_webview2_loader(build_dir, arch) {
        let dll_dst = profile_dir.join("WebView2Loader.dll");
        let _ = fs::copy(&dll_src, &dll_dst);
    }
}
