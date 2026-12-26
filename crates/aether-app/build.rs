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

fn find_windows_sdk_rc_exe(arch: &str) -> Option<PathBuf> {
    // 1. Explicit RC env var
    if let Ok(rc) = env::var("RC") {
        let p = PathBuf::from(rc);
        if p.is_file() {
            return Some(p);
        }
    }
    // 2. WindowsSdkDir + WindowsSDKVersion env vars (Developer Command Prompt / vsenv)
    if let Ok(sdk_dir) = env::var("WindowsSdkDir") {
        if let Ok(sdk_ver) = env::var("WindowsSDKVersion") {
            let ver = sdk_ver.trim_end_matches(['\\', '/']);
            let cand = PathBuf::from(&sdk_dir)
                .join("bin")
                .join(ver)
                .join(arch)
                .join("rc.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    // 3. Probe standard Windows Kits 10 installations (newest SDK version first)
    let kits_bases = [
        PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin"),
        PathBuf::from(r"C:\Program Files\Windows Kits\10\bin"),
    ];
    for base in &kits_bases {
        let Ok(entries) = fs::read_dir(base) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        for ver_dir in versions {
            for target_arch in [arch, "x64", "x86"] {
                let cand = ver_dir.join(target_arch).join("rc.exe");
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    // 4. Rely on PATH lookup as final fallback
    Some(PathBuf::from("rc.exe"))
}

fn try_prepare_mingw_default_manifest_override(out_path: &Path) -> Option<PathBuf> {
    let override_dir = out_path.join("mingw_manifest_override");
    fs::create_dir_all(&override_dir).ok()?;
    let empty_c = override_dir.join("empty_manifest.c");
    let empty_obj = override_dir.join("default-manifest.o");
    fs::write(
        &empty_c,
        "/* suppresses duplicate MinGW default-manifest.o */\n",
    )
    .ok()?;

    let mut candidates: Vec<String> = Vec::new();
    if let Ok(cc) = env::var("CC") {
        if !cc.trim().is_empty() {
            candidates.push(cc);
        }
    }
    candidates.push("gcc".to_string());
    candidates.push("x86_64-w64-mingw32-gcc".to_string());
    candidates.push("cc".to_string());

    for compiler in candidates {
        if let Ok(status) = Command::new(&compiler)
            .arg("-c")
            .arg(&empty_c)
            .arg("-o")
            .arg(&empty_obj)
            .status()
        {
            if status.success() && empty_obj.is_file() {
                return Some(override_dir);
            }
        }
    }
    None
}

fn embed_windows_resources(
    out_path: &Path,
    ico_path: Option<&Path>,
    manifest_path: Option<&Path>,
    arch: &str,
) {
    let mut rc_content = String::new();
    if let Some(ico) = ico_path {
        let ico_escaped = ico.to_string_lossy().replace('\\', "/");
        rc_content.push_str(&format!("1 ICON \"{ico_escaped}\"\n"));
    }
    if let Some(manifest) = manifest_path {
        let manifest_escaped = manifest.to_string_lossy().replace('\\', "/");
        // Resource ID 1, type 24 (RT_MANIFEST) embeds PerMonitorV2 + Win10/11 <supportedOS>.
        rc_content.push_str(&format!("1 24 \"{manifest_escaped}\"\n"));
    }
    if rc_content.is_empty() {
        return;
    }

    let rc_path = out_path.join("aether_resources.rc");
    if let Err(e) = fs::write(&rc_path, rc_content) {
        println!(
            "cargo:warning=Failed to write Windows resource script {}: {e}",
            rc_path.display()
        );
        return;
    }

    let is_msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");

    // Try MSVC Windows SDK `rc.exe` first when targeting MSVC
    if is_msvc {
        let res_path = out_path.join("aether_resources.res");
        if let Some(rc_exe) = find_windows_sdk_rc_exe(arch) {
            if let Ok(status) = Command::new(&rc_exe)
                .arg("/nologo")
                .arg("/fo")
                .arg(&res_path)
                .arg(&rc_path)
                .status()
            {
                if status.success() && res_path.is_file() {
                    println!("cargo:rustc-link-arg-bins={}", res_path.display());
                    return;
                }
            }
        }
        println!(
            "cargo:warning=rc.exe failed to compile Windows resources {} (arch={arch}); trying windres fallback",
            rc_path.display()
        );
    }

    // GNU/MinGW fallback via `windres`
    let obj_path = out_path.join("aether_resources.o");
    match Command::new("windres")
        .arg(&rc_path)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&obj_path)
        .status()
    {
        Ok(status) if status.success() && obj_path.is_file() => {
            if !is_msvc && manifest_path.is_some() {
                // MinGW/WinLibs GCC specs automatically link a bundled `default-manifest.o` via `%s`
                // that conflicts with custom `1 24` manifests (`.rsrc merge failure`). Supplying an
                // empty `default-manifest.o` via `-B` ensures ONLY Aether's PerMonitorV2 manifest is linked.
                if let Some(override_dir) = try_prepare_mingw_default_manifest_override(out_path) {
                    println!("cargo:rustc-link-arg-bins=-B{}", override_dir.display());
                }
            }
            println!("cargo:rustc-link-arg-bins={}", obj_path.display());
        }
        Ok(status) => {
            println!(
                "cargo:warning=Failed to embed Windows resources {}: windres exited with {status}",
                rc_path.display()
            );
        }
        Err(e) => {
            println!(
                "cargo:warning=Failed to embed Windows resources {}: could not invoke windres ({e})",
                rc_path.display()
            );
        }
    }
}

fn ensure_renderer_out_dir_exists() {
    if let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") {
        let renderer_dir = PathBuf::from(&manifest_dir)
            .join("..")
            .join("..")
            .join("out")
            .join("renderer");
        let index_html = renderer_dir.join("index.html");
        println!("cargo:rerun-if-changed={}", index_html.display());
        let is_release = env::var("PROFILE").as_deref() == Ok("release");
        if !index_html.is_file() {
            if is_release {
                panic!(
                    "Missing built renderer bundle at {}. Run `pnpm install --frozen-lockfile && pnpm build:renderer` before release builds.",
                    index_html.display()
                );
            }
            if fs::create_dir_all(&renderer_dir).is_ok() {
                let _ = fs::write(
                    &index_html,
                    "<!doctype html><html><head><meta charset=\"utf-8\"><title>Aether Browser</title></head><body></body></html>\n",
                );
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=../../assets/aether-icon.ico");
    println!("cargo:rerun-if-changed=../../out/renderer");
    ensure_renderer_out_dir_exists();

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let out_path = PathBuf::from(&out_dir);

    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    // 1. Embed Windows application icon (.ico) and PerMonitorV2 + Win10/11 app.manifest into
    //    aether-browser.exe via a single compiled resource object (MSVC rc.exe or GNU windres).
    if let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") {
        let crate_dir = PathBuf::from(&manifest_dir);
        let ico_path = crate_dir
            .join("..")
            .join("..")
            .join("assets")
            .join("aether-icon.ico");
        let manifest_path = crate_dir.join("app.manifest");

        let ico_opt = if ico_path.is_file() {
            Some(ico_path.as_path())
        } else {
            println!(
                "cargo:warning=Missing Windows application icon at {}",
                ico_path.display()
            );
            None
        };
        let manifest_opt = if manifest_path.is_file() {
            Some(manifest_path.as_path())
        } else {
            println!(
                "cargo:warning=Missing Windows application manifest at {}",
                manifest_path.display()
            );
            None
        };

        embed_windows_resources(&out_path, ico_opt, manifest_opt, arch);
    }

    // 2. Copy WebView2Loader.dll alongside aether-browser.exe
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
        if let Err(e) = fs::copy(&dll_src, &dll_dst) {
            println!(
                "cargo:warning=Failed to copy WebView2Loader.dll from {} to {}: {e}",
                dll_src.display(),
                dll_dst.display()
            );
        }
    } else {
        println!(
            "cargo:warning=Could not locate WebView2Loader.dll under {} for arch={arch}",
            build_dir.display()
        );
    }
}
