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
//!
//! 启动自诊断（阶段 5 增强）：一次日志即可判定窗口是否创建成功、软件 OpenGL 全套 DLL
//! 是否齐全、缺失哪个：
//! - 6 个 DLL 完整性清单（opengl32 / libgallium_wgl / 4 个 VC 运行库），逐个写「存在 / 缺失 + 字节数」，
//!   缺失写 `WARN: missing <name>`，末尾汇总 `DLL check: N/6 present, missing=[...]`；
//! - 进入事件循环前写 `entering event loop...`；
//! - 第一帧（`eframe::App::update` 首次调用）写 `GUI: first frame rendered — window is up` + `GL: version=...`；
//! - `run_native` 返回写 `eframe exited normally` / `eframe error: <e>`。

// release 构建：Windows 下以 GUI 子系统启动，避免双击弹 console 黑框。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)]

use youmeng_app::diag::{log_dll_checklist, log_line};
use youmeng_app::YoumengApp;

/// 安装 panic hook：把 panic 信息 + backtrace 落到日志文件。
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        log_line(&format!("PANIC: {info}\nbacktrace:\n{bt}"));
    }));
}

/// Windows 未处理异常（SEH）捕获：捕获 Rust panic hook **捕获不到**的
/// 访问越界（0xC0000005）、D3D12/显卡驱动崩溃（0xC0000409 等）。
///
/// 这类崩溃发生在原生代码里，Rust 的 panic 机制完全不参与，进程会被内核直接结束，
/// 表现就是「首帧后闪退、日志里没有任何 PANIC」。用 kernel32 的
/// `SetUnhandledExceptionFilter` 注册回调，在进程被终止前把异常码与崩溃地址写进日志。
///
/// 仅动态声明 kernel32 的这一个符号（不引入 windows-sys 依赖），避免新增 crate。
#[cfg(windows)]
mod seh {
    use std::ffi::c_void;

    /// `EXCEPTION_RECORD` 的最小布局（只取本回调需要的前 4 个字段；x64 指针 8 字节）。
    #[repr(C)]
    struct ExceptionRecord {
        exception_code: u32,
        exception_flags: u32,
        exception_record: *mut ExceptionRecord,
        exception_address: *mut c_void,
        number_parameters: u32,
        // _ExceptionInformation[15] 省略：本回调不读取。
    }

    #[repr(C)]
    struct ExceptionPointers {
        exception_record: *mut ExceptionRecord,
        context_record: *mut c_void,
    }

    type TopLevelExceptionFilter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetUnhandledExceptionFilter(
            filter: TopLevelExceptionFilter,
        ) -> TopLevelExceptionFilter;
    }

    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

    unsafe extern "system" fn handle_exception(info: *mut ExceptionPointers) -> i32 {
        if let Some(ep) = info.as_ref() {
            if let Some(rec) = ep.exception_record.as_ref() {
                let code = rec.exception_code;
                let addr = rec.exception_address;
                youmeng_app::diag::log_line(&format!(
                    "SEH: code=0x{code:08X} addr=0x{addr:p} (unhandled exception captured)"
                ));
            } else {
                youmeng_app::diag::log_line("SEH: unhandled exception (null ExceptionRecord)");
            }
        } else {
            youmeng_app::diag::log_line("SEH: unhandled exception (null ExceptionPointers)");
        }
        // 只负责落盘；返回 CONTINUE_SEARCH 交给系统默认处理（终止进程 / 生成 dump）。
        EXCEPTION_CONTINUE_SEARCH
    }

    pub fn install() {
        unsafe {
            let prev = SetUnhandledExceptionFilter(handle_exception);
            youmeng_app::diag::log_line(&format!(
                "SEH: SetUnhandledExceptionFilter installed (prev=0x{:p})",
                prev as *const c_void
            ));
        }
    }
}

/// 诊断：检测 exe 同目录是否存在 `opengl32.dll`（Mesa llvmpipe 软件 OpenGL 兜底）。
///
/// Windows 同目录 DLL 优先于 System32 加载；若本目录带了 Mesa 的 opengl32.dll，
/// 即可在无 GPU 驱动（仅 OpenGL 1.1）的 RDP/虚拟机上获得 OpenGL 4.x 的 CPU 渲染。
/// 注意：真正干活的实现是 `libgallium_wgl.dll`，仅 opengl32.dll 存在而它缺失时 GL 仍会失败，
/// 因此这份「来源」日志之外，`log_dll_checklist()` 会给出全套 6 个 DLL 的完整清单。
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
    // Windows：注册 SEH 未处理异常过滤器，捕获 panic hook 捕获不到的驱动 / AV 崩溃。
    #[cfg(windows)]
    seh::install();
    write_startup_log();
    log_opengl_dll_source();
    // 6 个 DLL 完整性清单（重点：libgallium_wgl.dll 才是 Mesa 的真正实现）。
    log_dll_checklist();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 720.0])
            .with_min_inner_size([480.0, 360.0])
            .with_title("Youmeng Reader (Rust MVP)"),
        ..Default::default()
    };

    log_line("entering event loop...");
    match eframe::run_native(
        "Youmeng Reader (Rust MVP)",
        options,
        Box::new(|cc| Ok(Box::new(YoumengApp::new(cc)))),
    ) {
        Ok(()) => {
            log_line(&format!(
                "eframe exited normally (frames={})",
                youmeng_app::diag::frames_rendered()
            ));
            Ok(())
        }
        Err(e) => {
            log_line(&format!("eframe error: {e}"));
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
