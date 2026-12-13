//! 主题工具：ARGB <-> `Color32`、按偏好解析前景/背景色、CJK 字体加载、
//! 用户字体扫描与 `font_id` 应用、全书主题（app.themeMode）映射到 egui 主题。

use std::path::Path;

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId};
use youmeng_core::settings::{ReaderPreferences, ThemeMode};

/// `0xAARRGGBB` -> egui `Color32`。
pub fn argb_to_color32(v: u32) -> Color32 {
    let a = ((v >> 24) & 0xff) as u8;
    let r = ((v >> 16) & 0xff) as u8;
    let g = ((v >> 8) & 0xff) as u8;
    let b = (v & 0xff) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// `Color32` -> `0xAARRGGBB`。
pub fn color32_to_argb(c: Color32) -> u32 {
    let [r, g, b, a] = c.to_array();
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

/// 解析当前偏好下的 (正文色, 背景色)。
pub fn resolve_theme(prefs: &ReaderPreferences) -> (Color32, Color32) {
    let dark = matches!(prefs.theme_mode, ThemeMode::Dark);
    let base = prefs.palette_id.colors();
    let (mut text_u, mut bg_u) = if let Some(p) = base {
        if dark {
            (p.dark_text, p.dark_bg)
        } else {
            (p.light_text, p.light_bg)
        }
    } else {
        (0xff1c1b1f_u32, 0xfffffdf8_u32)
    };
    if dark {
        if let Some(v) = prefs.dark_text_color {
            text_u = v;
        }
        if let Some(v) = prefs.dark_bg_color {
            bg_u = v;
        }
    } else {
        if let Some(v) = prefs.light_text_color {
            text_u = v;
        }
        if let Some(v) = prefs.light_bg_color {
            bg_u = v;
        }
    }
    (argb_to_color32(text_u), argb_to_color32(bg_u))
}

/// 按应用主题（`app.themeMode`）设置 egui 全局主题。
pub fn apply_app_theme(ctx: &Context, mode: ThemeMode) {
    let pref = match mode {
        ThemeMode::System => egui::ThemePreference::System,
        ThemeMode::Light => egui::ThemePreference::Light,
        ThemeMode::Dark => egui::ThemePreference::Dark,
    };
    ctx.set_theme(pref);
}

/// 内置 CJK 字体：Noto Sans CJK SC 子集（GB2312 常用字，SIL OFL 1.1）。
///
/// 由 `include_bytes!` 编进二进制，Windows / Linux 均可用，**不再依赖系统字体目录**
/// —— 这修复了 egui 默认字体（Ubuntu-Light + NotoEmoji）不含 CJK 字形、中文显示成
/// 方块 / 空白的问题（尤其 Windows 上原先的 Linux 系统字体路径全部失效）。
///
/// 路径相对本文件（`crates/app/src/ui/theme.rs`）：
/// `../../assets/fonts/NotoSansSC-Regular.otf` -> `crates/app/assets/fonts/NotoSansSC-Regular.otf`
const CJK_FONT: &[u8] = include_bytes!("../../assets/fonts/NotoSansSC-Regular.otf");

/// 构造带内置 CJK 字体的 `FontDefinitions`：
/// - `Proportional` 家族**首位**插入 `cjk`（正文 / 界面优先用中文字体）；
/// - `Monospace` 家族**末尾**追加 `cjk`（等宽缺字时回退到中文）。
fn base_font_definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    defs.font_data
        .insert("cjk".to_owned(), FontData::from_static(CJK_FONT));
    defs.families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "cjk".to_owned());
    defs.families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("cjk".to_owned());
    defs
}

/// 安装内置 CJK 字体到 egui 上下文（替代旧的在系统目录里找字体的逻辑）。
///
/// 无论默认阅读还是用户自定义字体，中文都能正常显示。
pub fn install_cjk_fonts(ctx: &Context) {
    ctx.set_fonts(base_font_definitions());
}

/// 扫描 `<data_root>/fonts/` 下的 `.ttf` / `.otf`，返回文件名（排序、去重）。
pub fn user_font_files(data_root: &Path) -> Vec<String> {
    let dir = data_root.join("fonts");
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            let is_font = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| {
                    let e = e.to_ascii_lowercase();
                    e == "ttf" || e == "otf"
                })
                .unwrap_or(false);
            if is_font {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    out.push(name.to_string());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// 应用读者字体 `font_id`：在默认字体族首位插入该字体并指向 `<data_root>/fonts/<name>`。
///
/// 返回 `Ok("default")`（系统默认）、`Ok("loaded: <name>")`（加载成功）、
/// `Err(msg)`（找不到 / 解析失败，调用方回退默认并提示）。
pub fn apply_reader_font(
    ctx: &Context,
    font_id: Option<&str>,
    data_root: &Path,
) -> Result<String, String> {
    let Some(name) = font_id else {
        install_cjk_fonts(ctx);
        return Ok("default".to_string());
    };
    // 防止路径穿越：只取文件名部分。
    let safe_name = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    let path = data_root.join("fonts").join(safe_name);
    let bytes = std::fs::read(&path).map_err(|e| format!("读取字体 {path:?} 失败: {e}"))?;
    // 以内置 CJK 字体为基底：用户字体放 Proportional 首位，内置 cjk 退居次席作为
    // 中文回退（用户字体若无中文字形，汉字仍能正常显示）。
    let mut defs = base_font_definitions();
    defs.font_data
        .insert("user_font".to_owned(), FontData::from_owned(bytes));
    defs.families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "user_font".to_owned());
    defs.families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("user_font".to_owned());
    ctx.set_fonts(defs);
    Ok(format!("loaded: {safe_name}"))
}

/// 供渲染用的字体：自定义字体已注入 Proportional 家族首部，直接用 proportional。
pub fn reader_font_id(prefs: &ReaderPreferences) -> FontId {
    FontId::proportional(prefs.font_size)
}
