use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app_res.o");
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let obj = out_dir.join("app_res.o");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));

    let windres = env::var("WINDRES")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let bundled = manifest.join(".toolchain").join("mingw64").join("bin").join("windres.exe");
            if bundled.is_file() {
                return Some(bundled.to_string_lossy().to_string());
            }
            for c in ["x86_64-w64-mingw32-windres", "windres"] {
                if Command::new(c)
                    .arg("--version")
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                {
                    return Some(c.to_string());
                }
            }
            None
        });

    let mut built = false;
    if let Some(w) = windres {
        let status = Command::new(&w)
            .arg("--input")
            .arg("assets/app.rc")
            .arg("--output")
            .arg(&obj)
            .arg("--output-format=coff")
            .arg("--include-dir")
            .arg("assets")
            .arg("--codepage=65001")
            .status();
        if let Ok(st) = status {
            if st.success() {
                built = true;
            }
        }
    }
    if !built {
        let prebuilt = manifest.join("assets").join("app_res.o");
        if prebuilt.is_file() {
            fs::copy(&prebuilt, &obj).expect("复制预编译资源对象失败");
            built = true;
            println!("cargo:warning=windres 不可用（未安装或缺少 gcc 预处理），已使用预编译资源对象 assets/app_res.o");
        }
    }
    assert!(built, "没有可用 windres，且缺少 assets/app_res.o");
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
