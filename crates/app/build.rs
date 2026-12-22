//! Embed the custom 柚 application icon into the Windows PE executable.
//! Runtime window/tray icons are loaded from the same asset by `youmeng_app::icon`.
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon/youmeng.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico = manifest.join("assets").join("icon").join("youmeng.ico");
    let local_ico = out.join("youmeng.ico");
    fs::copy(&ico, &local_ico).expect("copy icon for rc.exe");
    let rc_path = out.join("youmeng_icon.rc");
    fs::write(&rc_path, "1 ICON \"youmeng.ico\"\n").expect("write icon resource script");
    let res_path = out.join("youmeng_icon.res");
    // The cargo-env.bat used for local builds calls VsDevCmd, so rc.exe is on PATH.
    let status = Command::new("rc.exe")
        .current_dir(&out)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .expect("rc.exe (Windows SDK Resource Compiler) must be available in the VS developer environment");
    assert!(status.success(), "rc.exe failed to compile the application icon resource");
    // A .res file can be passed directly to the MSVC linker as an extra input.
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
