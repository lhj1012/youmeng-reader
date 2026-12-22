//! Custom “柚” application icon (generated from the bold glyph on a jade/teal tile).
//! The same `.ico` is embedded into the executable by `build.rs`; this module decodes
//! the 256px RGBA preview for winit/egui's window and taskbar icon.

/// 窗口 / 任务栏按钮（状态栏）图标：`ViewportBuilder::with_icon(app_icon())`。
pub fn app_icon() -> egui::IconData {
    let decoded = image::load_from_memory(include_bytes!("../assets/icon/youmeng_256.png"))
        .expect("embedded application icon is a valid PNG")
        .to_rgba8();
    egui::IconData {
        rgba: decoded.into_raw(),
        width: 256,
        height: 256,
    }
}

/// egui 纹理里「柚」图标的资源名（ctx.data 缓存键）。
const BRAND_TEX_ID: &str = "youmeng_brand_icon_tex";

/// 取得界面左上角品牌区要显示的自定义「柚」图标纹理（只解码/上传一次，缓存在 `ctx`）。
///
/// 与 exe 内嵌 `.ico` / 窗口图标是同一张图：青绿圆角方块 + 米白粗体「柚」。
pub fn brand_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let existing = ctx.data(|d| d.get_temp::<egui::TextureHandle>(egui::Id::new(BRAND_TEX_ID)));
    if let Some(tex) = existing {
        return tex;
    }
    let decoded = image::load_from_memory(include_bytes!("../assets/icon/youmeng_256.png"))
        .expect("embedded application icon is a valid PNG")
        .to_rgba8();
    let (w, h) = (decoded.width() as usize, decoded.height() as usize);
    let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &decoded.into_raw());
    let tex = ctx.load_texture(BRAND_TEX_ID, img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(BRAND_TEX_ID), tex.clone()));
    tex
}
