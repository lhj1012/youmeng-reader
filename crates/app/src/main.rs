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
//!
//! GL 后端选择（阶段 7）：默认强制 Mesa **llvmpipe 软件渲染**。
//! 实测 AMD Radeon RX 6650 XT 上随包 Mesa 26.3.1 的 **D3D12 硬件后端在首帧 present
//! （swap）阶段崩溃**（日志停在 `frame 1 update end` 后再无 frame 2，且该崩溃绕过
//! `SetUnhandledExceptionFilter`，无 SEH 落盘）。因此默认改成纯 CPU 的 llvmpipe：
//! - 默认（无参数、无环境变量）→ `GALLIUM_DRIVER=llvmpipe` + `LIBGL_ALWAYS_SOFTWARE=1`；
//! - 想用显卡加速 → 命令行加 `--hardware`，或设 `YOUMENG_GL=d3d12` / `YOUMENG_GL=hardware`
//!   （大小写不敏感），此时不改写这两个变量，交给 Mesa 自选后端（D3D12）。
//! 必须在 `eframe::run_native`（即加载 opengl32.dll / 创建 GL 上下文）**之前**设置，
//! 因为 Mesa 在 DLL 初始化时读取这些环境变量。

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

/// 判定本次运行是否**显式**要求走硬件 OpenGL（Mesa D3D12 后端）。
///
/// 三种开启方式（任一命中即视为「硬件」）：
/// - 命令行参数含 `--hardware`（也不接受 `-h`，避免与 help 冲突）；
/// - 环境变量 `YOUMENG_GL` 取值为 `d3d12` / `hardware`（大小写不敏感，允许首尾空白）。
/// - 「窗口与托盘 → 显卡加速」设置项（`performance.hardware_gl`）。
///
/// 除此之外一律默认软件渲染：这是阶段 7 修复的核心——首帧 present 阶段崩溃
/// 只发生在 D3D12 后端，llvmpipe 不受影响。
fn wants_hardware_gl() -> bool {
    if std::env::args().skip(1).any(|a| a == "--hardware") {
        return true;
    }
    match std::env::var("YOUMENG_GL") {
        Ok(v) => {
            let v = v.trim().to_ascii_lowercase();
            return v == "d3d12" || v == "hardware";
        }
        Err(_) => {}
    }
    let root = youmeng_core::paths::resolve_data_root();
    match youmeng_core::store::Store::open(root.join("library.db")) {
        Ok(store) => youmeng_app::performance::hardware_gl_from_store(&store),
        Err(_) => false,
    }
}

/// 在加载 `opengl32.dll` / 创建 GL 上下文**之前**决定 Mesa 后端，并写日志。
///
/// Mesa 在 DLL 初始化阶段读取环境变量，所以这段必须放在 `eframe::run_native` 之前，
/// 越早越好（本函数在 `real_main` 里紧跟 panic hook / SEH 之后调用）。
///
/// - 默认：`GALLIUM_DRIVER=llvmpipe` + `LIBGL_ALWAYS_SOFTWARE=1` → 纯 CPU 软件渲染；
/// - `--hardware` 或 `YOUMENG_GL=d3d12|hardware`：不改写这两个变量，保留用户/系统环境，
///   让 Mesa 自选真实硬件后端（本机即 D3D12 on AMD RX 6650 XT）。
fn select_gl_backend() {
    let hardware = wants_hardware_gl();
    if hardware {
        // 硬件分支：不主动设置/清除软件变量。若用户外层 bat 已设了软件变量，
        // 尊重其显式设置（`--hardware` 只表示「别强制软件」，不强行抢回硬件）。
        let how = if std::env::args().skip(1).any(|a| a == "--hardware") {
            "--hardware"
        } else if std::env::var("YOUMENG_GL").is_ok() {
            "YOUMENG_GL"
        } else {
            "性能设置"
        };
        log_line(&format!("GL backend: d3d12 (hardware, requested via {how})"));
        return;
    }

    // 软件分支（默认）。本工程 edition = 2021（见 workspace Cargo.toml），
    // `std::env::set_var` 在该 edition 下仍是安全函数，无需 `unsafe`。
    // —— 若日后升级到 edition 2024，此处需改为 `unsafe { std::env::set_var(..) }`：
    //    因为 Rust 1.80+ 将 set_var/remove_var 标为 unsafe（其它线程读 env 会造成数据竞争）。
    //    本调用发生在 `main` 最开始、尚未创建任何线程 / 加载 GL，单线程写入是安全的。
    std::env::set_var("GALLIUM_DRIVER", "llvmpipe");
    std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
    log_line("GL backend: llvmpipe (software, default)");
    log_line("GL backend: set GALLIUM_DRIVER=llvmpipe LIBGL_ALWAYS_SOFTWARE=1");
    tune_llvmpipe_threads();
}

/// 限制 llvmpipe 的光栅化线程数。
///
/// llvmpipe 默认按 CPU 核数开线程（本机 12 核 12 线程）。每次重绘要在这些线程间
/// 同步/栅栏，线程越多同步开销越大：同一帧 960×720 文本，12 线程要 23.5ms CPU、
/// 4 线程 15.5ms、2 线程 14ms；而墙钟时间 12 线程 3.7ms、2 线程 7.4ms —— 都还在
/// 60fps 的 16.7ms 预算内。自动阅读 60fps 滚动实测：默认 141% 单核 → 4 线程 93%。
///
/// 实测（12 核，60fps 连续滚动）：12 线程 141%、6 线程 100%、4 线程 93%、
/// 3 线程 86%、2 线程 84%；墙钟同理 3.7ms → 5.5ms → 7.4ms（都远小于 16.7ms 预算）。
/// 所以按核数取 1/2/3 线程，既保住 60fps 又把同步开销压到最低。
/// 用户显式设了 `LP_NUM_THREADS` 就尊重用户（整套 Mesa 都认这个变量）。
fn tune_llvmpipe_threads() {
    if std::env::var_os("LP_NUM_THREADS").is_some() {
        log_line("llvmpipe: LP_NUM_THREADS already set by environment, keep it");
        return;
    }
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let threads = match cores {
        0..=2 => 1,
        3..=6 => 2,
        _ => 3,
    };
    std::env::set_var("LP_NUM_THREADS", threads.to_string());
    log_line(&format!(
        "llvmpipe: {threads} rasterizer threads (cores={cores}, LP_NUM_THREADS)"
    ));
}

/// 读取上次关闭窗口时保存的内尺寸（`app_settings` → `window.size.v1`）。
///
/// 必须在 `run_native` 之前调用（窗口一创建就按这个尺寸出现）。
/// 任何失败（库不存在 / 值损坏）都回落到默认 960×720，不阻塞启动。
fn load_window_size() -> [f32; 2] {
    let root = youmeng_core::paths::resolve_data_root();
    let db = root.join("library.db");
    match youmeng_core::store::Store::open(&db) {
        Ok(store) => youmeng_app::window::load(&store),
        Err(_) => youmeng_app::window::DEFAULT_SIZE,
    }
}

fn real_main() -> anyhow::Result<()> {
    install_panic_hook();
    // Windows：注册 SEH 未处理异常过滤器，捕获 panic hook 捕获不到的驱动 / AV 崩溃。
    #[cfg(windows)]
    seh::install();
    // 关键顺序：必须在 run_native（加载 opengl32.dll / 建 GL 上下文）之前决定后端。
    select_gl_backend();
    write_startup_log();
    log_opengl_dll_source();
    // 6 个 DLL 完整性清单（重点：libgallium_wgl.dll 才是 Mesa 的真正实现）。
    log_dll_checklist();

    // 上次关闭时的窗口大小（app_settings `window.size.v1`）；无记录用默认 960×720。
    let start_size = load_window_size();
    log_line(&format!("window size: start {:.0}x{:.0}", start_size[0], start_size[1]));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(start_size)
            .with_min_inner_size([320.0, 320.0])
            // 窗口标题栏 / 任务栏按钮（状态栏）图标 = 自定义「柚」图标（同 exe 内嵌 .ico）。
            .with_icon(youmeng_app::icon::app_icon())
            .with_title("Youmeng Reader"),
        // 视觉负载：关闭多重采样抗锯齿（multisampling=0）、垂直同步（vsync=false）
        // 与帧缓冲抖动（dithering=false，减少 banding 的同时省一点像素运算）。
        multisampling: 0,
        vsync: false,
        dithering: false,
        ..Default::default()
    };

    log_line("entering event loop...");
    match eframe::run_native(
        "Youmeng Reader",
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
