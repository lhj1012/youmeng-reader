//! 启动自诊断共享模块（二进制与 app 库共用）。
//!
//! 目的：一次运行产生的 `youmeng-reader.log` 就能判定：
//! - 启动配置（版本 / exe / data_dir / os / arch / windows）；
//! - exe 同目录软件 OpenGL + 动态 CRT 的 6 个 DLL 是否齐全、缺哪个；
//! - 是否进入事件循环、窗口是否真的创建并渲染出第一帧；
//! - 实际拿到的 OpenGL `GL_VERSION` / `GL_RENDERER`（判断当前是硬件驱动还是 Mesa llvmpipe）。
//!
//! 默认不创建任何日志文件：所有行只写 stderr（GUI 进程通常不可见）。
//! 排障时显式设置 `YOUMENG_LOG_FILE=1`（或使用 debug 构建）才会追加 exe 同目录的
//! `youmeng-reader.log`。这样正常运行时不会在程序目录自动生成/累积日志。

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// 已渲染帧计数：每次进入 `eframe::App::update` 就 +1。
///
/// 供两处使用：
/// - 逐帧 / 阶段日志（`frame N update begin` / `frame N <stage> drawn` / `frame N update end`）；
/// - `run_native` 退出时写 `eframe exited normally (frames=N)`。
///
/// 用进程级原子量而非 App 字段，是因为 `run_native` 返回后 App 已被 drop，
/// 主函数侧仍需拿到「本次共渲染了多少帧」。
pub static FRAME_COUNT: AtomicU64 = AtomicU64::new(0);

/// 进程启动时刻（首次调用 `ms_since_start` 时固定）：用于给性能相关日志打毫秒级相对时间，
/// 便于从一份日志里直接读出「打开书籍到正文出现」这类耗时。
pub fn ms_since_start() -> u128 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis()
}

/// 进入一帧时自增，返回本次的 1 基帧号。
pub fn bump_frame() -> u64 {
    FRAME_COUNT.fetch_add(1, Ordering::Relaxed) + 1
}

/// 当前累计已渲染帧数。
pub fn frames_rendered() -> u64 {
    FRAME_COUNT.load(Ordering::Relaxed)
}

/// 必须随包放在 exe 同级的 5 个 DLL：
/// - `opengl32.dll` + `libgallium_wgl.dll`：Mesa 软件 OpenGL（llvmpipe），无 GPU 驱动时也能拿到 GL 4.x；
/// - `vcruntime140.dll` / `vcruntime140_1.dll` / `msvcp140.dll`：MuPDF 使用动态 CRT（/MD）所需的 VC++ 运行库。
///   `concrt140.dll` 经 dumpbin 验证不被 exe 或其它随包 DLL 导入，已从绿色包移除。
pub const REQUIRED_DLLS: [&str; 5] = [
    "opengl32.dll",
    "libgallium_wgl.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
];

/// 是否显式允许写日志文件。默认 release 不落盘；排障时设置 YOUMENG_LOG_FILE=1。
pub fn file_logging_enabled() -> bool {
    cfg!(debug_assertions)
        || matches!(
            std::env::var("YOUMENG_LOG_FILE").ok().as_deref(),
            Some("1") | Some("true") | Some("TRUE")
        )
}

/// 是否输出性能采样日志（帧率 / 帧耗时 / 字形图集占用）。默认关闭，
/// 排障时设置 `YOUMENG_PERF=1`（配合 `YOUMENG_LOG_FILE=1` 落盘）。
pub fn perf_logging_enabled() -> bool {
    matches!(
        std::env::var("YOUMENG_PERF").ok().as_deref(),
        Some("1") | Some("true") | Some("TRUE")
    )
}

/// 计算日志文件路径：优先 exe 同目录的 `youmeng-reader.log`，不可写则退回临时目录。
pub fn log_file_path() -> PathBuf {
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

/// 追加一行带时间戳的日志。stderr 始终输出；只有显式启用文件日志时才落盘。
pub fn log_line(msg: &str) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if file_logging_enabled() {
        let path = log_file_path();
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "[{ts}] {msg}");
        }
    }
    eprintln!("{msg}");
}

/// 检查 exe 同目录的某个 DLL：存在返回其字节数，缺失返回 `None`。
pub fn dll_status(name: &str) -> Option<u64> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let p = dir.join(name);
    match std::fs::metadata(&p) {
        Ok(m) if m.is_file() => Some(m.len()),
        _ => None,
    }
}

/// 逐个检查 5 个 DLL，每个输出一行「存在 / 缺失（字节数）」，末尾汇总
/// `DLL check: N/5 present, missing=[...]`。返回 `(present_count, missing_names)`。
pub fn log_dll_checklist() -> (usize, Vec<String>) {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.display().to_string()))
        .unwrap_or_else(|| "<unknown>".to_string());
    log_line(&format!("--- DLL integrity check (dir={dir}) ---"));

    let mut present = 0usize;
    let mut missing: Vec<String> = Vec::new();
    for name in REQUIRED_DLLS {
        match dll_status(name) {
            Some(size) => {
                present += 1;
                log_line(&format!("DLL {name}: present ({size} bytes)"));
            }
            None => {
                missing.push(name.to_string());
                log_line(&format!("WARN: missing {name}"));
            }
        }
    }

    let missing_str = format!("[{}]", missing.join(", "));
    log_line(&format!(
        "DLL check: {present}/{} present, missing={missing_str}",
        REQUIRED_DLLS.len()
    ));
    (present, missing)
}
