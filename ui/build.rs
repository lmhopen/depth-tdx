// Embed the application icon into the Windows executable.
//
// On Windows the exe's icon (Explorer, taskbar, ...) comes from a resource
// compiled into the binary. We compile assets/depth.ico with windres (MinGW)
// and link the resulting .res into the final binary.
use std::process::Command;
use std::path::{Path, PathBuf};
use std::env;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = manifest_dir
        .parent()
        .unwrap_or(&manifest_dir)
        .join("assets")
        .join("depth.ico");

    if !ico.exists() {
        println!("cargo:warning=assets/depth.ico not found; skipping icon embedding");
        return;
    }

    // Locate a 64-bit windres.
    let windres_candidates = [
        r"D:\mingw64\bin\windres.exe",
        r"C:\mingw64\bin\windres.exe",
    ];
    let windres = windres_candidates
        .iter()
        .find(|p| Path::new(p).exists())
        .map(|s| *s)
        .unwrap_or("windres");

    // If we fell back to PATH, make sure it actually resolves; if not, skip.
    if windres == "windres" {
        // best-effort: try running it
        if Command::new("windres").arg("--version").output().is_err() {
            println!("cargo:warning=windres not found; skipping icon embedding");
            return;
        }
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc = out_dir.join("icon.rc");
    let res = out_dir.join("icon.res");

    let ico_str = ico.display().to_string().replace('\\', "/");
    std::fs::write(&rc, format!("1 ICON \"{}\"\n", ico_str)).unwrap();

    let status = Command::new(windres)
        .arg("-i").arg(&rc)
        .arg("-o").arg(&res)
        .arg("-F").arg("pe-x86-64")
        .status();

    match status {
        Ok(s) if s.success() => {}
        Ok(s) => {
            println!("cargo:warning=windres failed with status {}; skipping icon", s);
            return;
        }
        Err(e) => {
            println!("cargo:warning=failed to run windres ({}); skipping icon", e);
            return;
        }
    }

    println!("cargo:rustc-link-arg={}", res.display());
    println!("cargo:rerun-if-changed={}", ico.display());
    println!("cargo:rerun-if-changed=build.rs");
}
