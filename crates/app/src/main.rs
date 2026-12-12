//! Youmeng Reader —— Rust + egui MVP 垂直切片。
//!
//! 本机无显示，只能 `cargo build`；`cargo run` 会因无 display 报错，属正常。
//!
//! 启动健壮性（阶段 2 修复）：
//! - release 构建使用 Windows GUI 子系统，双击不再弹黑框；
//! - 安装 panic hook，panic 信息 + backtrace 写入 exe 同目录 `youmeng-reader.log`；
//! - 启动即写一条日志（版本 / exe 路径 / 数据目录 / OS / 是否 Windows）；
//! - `eframe::run_native` 的错误也被捕获写日志，最外层失败写日志并 `exit(1)`，
//!   保证即使起不来也一定留下可诊断的日志，而不是一闪而过。

// release 构建：Windows 下以 GUI 子系统启动，避免双击弹 console 黑框。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)]

mod ui;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use ui::YoumengApp;

/// 计算日志文件路径：优先 exe 同目录的 `youmeng-reader.log`，不可写则退回临时目录。
fn log_file_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("youmeng-reader.log");
            // 探测是否真的能创建 / 追加。
            if OpenOptions::new()
                .create(true)
                .append(true)
                .open(&p)
                .is_ok()
            {
                return p;
            }
        }
    }
    std::env::temp_dir().join("youmeng-reader.log")
}

/// 追加一行带时间戳的日志，并同时尝试写到 stderr（debug 构建可见）。
fn log_line(msg: &str) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = log_file_path();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{ts}] {msg}");
    }
    eprintln!("{msg}");
}

/// 安装 panic hook：把 panic 信息 + backtrace 落到日志文件。
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        log_line(&format!("PANIC: {info}\nbacktrace:\n{bt}"));
    }));
}

/// 诊断：检测 exe 同目录是否存在 `opengl32.dll`（Mesa llvmpipe 软件 OpenGL 兜底）。
///
/// Windows 同目录 DLL 优先于 System32 加载；若本目录带了 Mesa 的 opengl32.dll，
/// 即可在无 GPU 驱动（仅 OpenGL 1.1）的 RDP/虚拟机上获得 OpenGL 4.x 的 CPU 渲染。
fn log_opengl_dll_source() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local = dir.join("opengl32.dll");
            if local.is_file() {
                let size = std::fs::metadata(&local).map(|m| m.len()).unwrap_or(0);
                log_line(&format!(
                    "opengl32.dll: LOCAL (exe-dir) {} ({} bytes) — Mesa software GL fallback present",
                    local.display(),
                    size
                ));
            } else {
                log_line(&format!(
                    "opengl32.dll: NOT in exe dir ({}); will use system OpenGL (may be 1.1 / <2.0 on RDP/VM)",
                    dir.display()
                ));
            }
        }
    }
}

/// 写入启动日志：版本、exe 路径、解析出的数据目录、OS、是否 Windows。
fn write_startup_log() {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "<unknown>".to_string());
    let data_root = youmeng_core::paths::resolve_data_root();
    let ver = env!("CARGO_PKG_VERSION");
    log_line(&format!(
        "=== youmeng-reader start === version={ver} exe={exe} data_dir={} os={} arch={} windows={}",
        data_root.display(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(windows),
    ));
    let state = if data_root.is_dir() {
        "exists"
    } else {
        "MISSING(unwritable?)"
    };
    log_line(&format!("data_dir {state}: {}", data_root.display()));
}

fn real_main() -> anyhow::Result<()> {
    install_panic_hook();
    write_startup_log();
    log_opengl_dll_source();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 720.0])
            .with_min_inner_size([480.0, 360.0])
            .with_title("Youmeng Reader (Rust MVP)"),
        ..Default::default()
    };

    match eframe::run_native(
        "Youmeng Reader (Rust MVP)",
        options,
        Box::new(|cc| Ok(Box::new(YoumengApp::new(cc)))),
    ) {
        Ok(()) => {
            log_line("eframe exited normally");
            Ok(())
        }
        Err(e) => {
            log_line(&format!("FATAL: eframe::run_native failed: {e}"));
            Err(anyhow::anyhow!("eframe 启动失败: {e}"))
        }
    }
}

fn main() {
    // 收敛所有 `?`：任何失败都写日志并 exit(1)，保证日志一定留下。
    if let Err(e) = real_main() {
        log_line(&format!("FATAL: {e:#}"));
        std::process::exit(1);
    }
}
