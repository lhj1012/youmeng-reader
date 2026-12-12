//! 主题工具：ARGB <-> `Color32`、按偏好解析前景/背景色、CJK 字体加载。

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily};
use xaocen_core::settings::{ReaderPreferences, ThemeMode};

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

/// 尝试从系统字体目录加载一个 CJK 字体（找不到则保持 egui 默认字体）。
pub fn install_cjk_fonts(ctx: &Context) {
    const CANDIDATES: &[&str] = &[
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/arphic/uming.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/system/fonts/NotoSansCJK-Regular.ttc",
    ];
    for path in CANDIDATES {
        if let Ok(bytes) = std::fs::read(path) {
            let mut defs = FontDefinitions::default();
            defs.font_data
                .insert("cjk".to_owned(), FontData::from_owned(bytes));
            defs.families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk".to_owned());
            defs.families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk".to_owned());
            ctx.set_fonts(defs);
            return;
        }
    }
}
