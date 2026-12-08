//! Windows (GNU toolchain): embed the app icon and version info in Pouch.exe.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/windows/pouch.rc");
    println!("cargo:rerun-if-changed=assets/pouch.ico");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os != "windows" || env != "gnu" {
        return;
    }
    let windres = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("pouch-res.o");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut nums: Vec<&str> = version.split(['.', '-']).take(3).collect();
    nums.resize(4, "0");
    let status = Command::new(&windres)
        .arg(format!("-DPOUCH_VER_COMMAS={}", nums.join(",")))
        .arg(format!("-DPOUCH_VER_STR=\\\"{version}\\\""))
        .args(["-O", "coff", "-i", "packaging/windows/pouch.rc", "-o"])
        .arg(&out)
        .status();
    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", out.display()),
        _ => println!("cargo:warning=windres not found; Pouch.exe will have no icon"),
    }
}
