//! Windows 构建辅助：
//! 1. 将 `assets/dafeiyu.ico` 编译为 Win32 资源并链接进 `dafeiyu.exe`，使可执行文件与窗口具备专属图标；
//! 2. 将 `webview2-com-sys` 产出的 `WebView2Loader.dll` 自动复制到目标二进制旁。

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/dafeiyu.ico");

    #[cfg(target_os = "windows")]
    {
        use std::env;
        use std::fs;
        use std::path::PathBuf;
        use std::process::Command;

        let Ok(out_dir) = env::var("OUT_DIR").map(PathBuf::from) else {
            return;
        };

        // 1. 编译并链接 Windows 应用图标资源（同时支持 MSVC rc.exe 与 MinGW windres）
        if let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR").map(PathBuf::from) {
            let ico_path = manifest_dir.join("../../assets/dafeiyu.ico");
            if ico_path.is_file() {
                if let Ok(canonical_ico) = fs::canonicalize(&ico_path) {
                    let ico_str = canonical_ico
                        .to_string_lossy()
                        .trim_start_matches(r"\\?\")
                        .replace('\\', "/");
                    let rc_path = out_dir.join("dafeiyu_icon.rc");
                    let rc_content = format!("1 ICON \"{ico_str}\"\n");
                    if fs::write(&rc_path, rc_content).is_ok() {
                        let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
                        if target_env == "msvc" {
                            let res_file = out_dir.join("dafeiyu_icon.res");
                            let rc_exe = find_msvc_rc_exe();
                            let status = Command::new(&rc_exe)
                                .args([
                                    "/nologo",
                                    "/fo",
                                    res_file.to_string_lossy().as_ref(),
                                    rc_path.to_string_lossy().as_ref(),
                                ])
                                .status();
                            if matches!(status, Ok(s) if s.success()) && res_file.is_file() {
                                println!("cargo:rustc-link-arg={}", res_file.display());
                            }
                        } else {
                            let res_obj = out_dir.join("dafeiyu_icon.o");
                            let status = Command::new("windres")
                                .args([
                                    rc_path.to_string_lossy().as_ref(),
                                    "-O",
                                    "coff",
                                    "-o",
                                    res_obj.to_string_lossy().as_ref(),
                                ])
                                .status();
                            if matches!(status, Ok(s) if s.success()) && res_obj.is_file() {
                                println!("cargo:rustc-link-arg={}", res_obj.display());
                            }
                        }
                    }
                }
            }
        }

        // 2. 复制 WebView2Loader.dll 至输出目录旁
        let Some(build_dir) = out_dir.ancestors().nth(2) else {
            return;
        };
        let Some(profile_dir) = build_dir.parent() else {
            return;
        };
        let Ok(entries) = fs::read_dir(build_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("webview2-com-sys-") {
                let candidate = entry.path().join("out").join("x64").join("WebView2Loader.dll");
                if candidate.is_file() {
                    let dest = profile_dir.join("WebView2Loader.dll");
                    let _ = fs::copy(&candidate, &dest);
                    break;
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn find_msvc_rc_exe() -> std::path::PathBuf {
    use std::path::PathBuf;
    let kits_bin = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(&kits_bin) {
        let mut candidates: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("x64").join("rc.exe"))
            .filter(|p| p.is_file())
            .collect();
        candidates.sort();
        if let Some(latest) = candidates.pop() {
            return latest;
        }
    }
    PathBuf::from("rc.exe")
}
