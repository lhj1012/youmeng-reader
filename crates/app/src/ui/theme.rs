//! 主题工具：ARGB <-> `Color32`、按偏好解析前景/背景色、CJK 字体加载、
//! 用户字体扫描与 `font_id` 应用、全书主题（app.themeMode）映射到 egui 主题。

use std::path::Path;

use egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, TextStyle, Theme,
};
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
pub fn resolve_theme(ctx: &Context, prefs: &ReaderPreferences) -> (Color32, Color32) {
    let dark = resolve_dark(ctx, prefs.theme_mode);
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

/// 按应用主题（`app.themeMode`）设置 egui 全局主题，并应用 Material 3 视觉令牌。
///
/// 与 Flutter `AppTheme.dark()/light()` 对齐：背景/表面/主色/描边全部使用
/// `lib/design/tokens/app_tokens.dart` 里的 hex；圆角/控件高度/间距使用同一 token 表。
/// 解析当前应使用的明暗：System 跟随系统，缺省（无系统上报）走品牌深色。
pub fn resolve_dark(ctx: &Context, mode: ThemeMode) -> bool {
    match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => match ctx.system_theme() {
            Some(Theme::Light) => false,
            Some(Theme::Dark) => true,
            None => true,
        },
    }
}

pub fn apply_app_theme(ctx: &Context, mode: ThemeMode) {
    // 解析实际明暗：System 跟随系统，缺省（无系统上报）走品牌深色。
    let dark = resolve_dark(ctx, mode);
    let theme = if dark { Theme::Dark } else { Theme::Light };
    // 让 egui 自身（弹窗/菜单/输入框）也切到同一主题。
    ctx.set_theme(theme);
    apply_material_style(ctx, theme);
}

/// 解析当前主题对应的设计令牌色板（供自绘控件使用）。
pub fn current_palette(ctx: &Context) -> Palette {
    palette(ctx.theme() == Theme::Dark)
}

/// 设计令牌：数值直接取自 Flutter `lib/design/tokens/app_tokens.dart` 与
/// `lib/design/theme/app_theme.dart`、`lib/design/theme/app_typography.dart`。
pub mod tokens {
    // ---- 几何 token（app_tokens.dart）----
    pub const RADIUS_SMALL: f32 = 10.0;
    pub const RADIUS_MEDIUM: f32 = 14.0;
    pub const RADIUS_LARGE: f32 = 18.0;
    pub const CONTROL_HEIGHT: f32 = 36.0;
    pub const ICON_SIZE: f32 = 22.0;
    pub const MIN_TOUCH_TARGET: f32 = 44.0;

    // ---- 品牌色（app_tokens.dart 十六进制原值）----
    pub const PRIMARY: u32 = 0xFF44D9E6; // 青靛（ColorScheme.primary）
    pub const ACCENT: u32 = 0xFFFFBD4A; // 橙黄（ColorScheme.secondary）
    pub const SECONDARY: u32 = 0xFF2EB3FF; // 天蓝（ColorScheme.tertiary）
    pub const TERTIARY: u32 = 0xFFAFCFEE; // 青灰

    // ---- 深色中性色 ----
    pub const BACKGROUND: u32 = 0xFF0F1A1E;
    pub const SURFACE: u32 = 0xFF16262B;
    pub const ON_BACKGROUND: u32 = 0xFFE6F0F3;
    pub const ON_SURFACE: u32 = 0xFFC9DDE3;
    pub const OUTLINE: u32 = 0xFF2E434A;

    // ---- 浅色中性色 ----
    pub const LIGHT_BACKGROUND: u32 = 0xFFF4F7F8;
    pub const LIGHT_SURFACE: u32 = 0xFFFFFFFF;
    pub const LIGHT_ON_BACKGROUND: u32 = 0xFF16262B;
    pub const LIGHT_ON_SURFACE: u32 = 0xFF1C2B30;
    pub const LIGHT_OUTLINE: u32 = 0xFFB8C9CE;

    // ---- 字号阶梯（Flutter M3 2021 TextTheme；权重见 app_typography.dart）----
    pub const FONT_HEADLINE_SMALL: f32 = 24.0;
    pub const FONT_TITLE_LARGE: f32 = 22.0;
    pub const FONT_TITLE_MEDIUM: f32 = 16.0;
    pub const FONT_TITLE_SMALL: f32 = 14.0;
    pub const FONT_BODY_LARGE: f32 = 16.0;
    pub const FONT_BODY_MEDIUM: f32 = 14.0;
    pub const FONT_BODY_SMALL: f32 = 12.0;
    pub const FONT_LABEL_LARGE: f32 = 14.0;
    pub const FONT_LABEL_MEDIUM: f32 = 12.0;
    pub const FONT_LABEL_SMALL: f32 = 11.0;
    /// Dense settings typography (buttons, tabs, field labels) — intentionally smaller
    /// than reader/body typography so settings fit comfortably in narrow windows.
    pub const FONT_SETTINGS_TITLE: f32 = 20.0;
    pub const FONT_SETTINGS_BODY: f32 = 13.0;
    pub const FONT_SETTINGS_SMALL: f32 = 11.5;
    pub const FONT_BUTTON: f32 = 13.0;

    // ---- 布局 token（app_shell_contract.dart / library_page.dart / reader_chrome.dart）----
    pub const DESKTOP_BREAKPOINT: f32 = 720.0;
    pub const NAV_BAR_HEIGHT: f32 = 72.0; // NavigationBarThemeData.height
    pub const SIDEBAR_WIDTH: f32 = 224.0; // _DesktopSidebar width
    pub const SHELF_MAX_WIDTH: f32 = 1120.0; // library_page ConstrainedBox maxWidth
    pub const SHELF_GRID_MAX_EXTENT: f32 = 440.0;
    pub const SHELF_GRID_MAIN_EXTENT: f32 = 140.0;
    pub const SHELF_GRID_SPACING: f32 = 14.0;
    pub const SHELF_PAD_L: f32 = 24.0;
    pub const SHELF_PAD_T: f32 = 8.0;
    pub const SHELF_PAD_R: f32 = 24.0;
    pub const SHELF_PAD_B: f32 = 32.0;
    pub const COVER_WIDTH: f32 = 72.0; // BookCover width
    pub const COVER_ASPECT: f32 = 2.0 / 3.0;
    pub const CARD_INNER_PAD: f32 = 12.0; // _buildBookCard Padding.all(12)
    pub const COVER_DETAIL_GAP: f32 = 14.0;

    // ---- Reader chrome（reader_chrome.dart）----
    pub const READER_TOP_CHROME_HEIGHT: f32 = 78.0; // topChromeHeight 基线
    pub const READER_INFO_REGION: f32 = 38.0; // readerInfoRegionExtent
    pub const READER_BOTTOM_ITEM_HEIGHT: f32 = 62.0; // 底部操作项 SizedBox(height: 62)
    pub const READER_BOTTOM_ICON: f32 = 21.0; // Icon(icon, size: 21)
    pub const AA_CONTROL_HEIGHT: f32 = 32.0; // dense settings segmented controls
    pub const AA_CONTROL_RADIUS: f32 = 12.0; // _aaControlRadius
    pub const AA_SECTION_GAP: f32 = 12.0; // _aaSectionGap
}

/// Material 3 语义色板。显式 token 直接取十六进制；M3 派生色（onSurfaceVariant /
/// outlineVariant / surfaceContainer / secondaryContainer 等）由品牌 token
/// 按固定混合比例推导，保证同源而非随手取色。
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    pub secondary: Color32, // = ColorScheme.secondary（橙黄）
    pub tertiary: Color32,  // = ColorScheme.tertiary（天蓝）
    pub background: Color32,
    pub surface: Color32,
    pub surface_container: Color32,
    pub surface_container_high: Color32,
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub outline: Color32,
    pub outline_variant: Color32,
    pub secondary_container: Color32,
    pub on_secondary_container: Color32,
    pub error: Color32,
}

/// 两色线性混合（gamma 空间，按 t∈[0,1]）。用于推导 M3 surface/outline 系列。
fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()))
}

/// 公开的两色混合（供 widgets 自绘控件复用同一套派生逻辑）。
pub fn blend_public(a: Color32, b: Color32, t: f32) -> Color32 {
    blend(a, b, t)
}

/// 构造明/暗两套 Material 3 色板。
pub fn palette(dark: bool) -> Palette {
    let primary = argb_to_color32(tokens::PRIMARY);
    let secondary = argb_to_color32(tokens::ACCENT);
    let tertiary = argb_to_color32(tokens::SECONDARY);
    if dark {
        let background = argb_to_color32(tokens::BACKGROUND);
        let surface = argb_to_color32(tokens::SURFACE);
        let on_surface = argb_to_color32(tokens::ON_SURFACE);
        let outline = argb_to_color32(tokens::OUTLINE);
        Palette {
            dark: true,
            primary,
            on_primary: Color32::from_rgb(0x06, 0x2c, 0x30),
            primary_container: blend(primary, background, 0.72),
            on_primary_container: blend(primary, Color32::WHITE, 0.35),
            secondary,
            tertiary,
            background,
            surface,
            // M3 surfaceContainer：surface 向 onSurface 提亮 6% / 11%
            surface_container: blend(surface, on_surface, 0.06),
            surface_container_high: blend(surface, on_surface, 0.11),
            on_surface,
            // onSurfaceVariant：onSurface 向背景收敛 42%
            on_surface_variant: blend(on_surface, background, 0.42),
            outline,
            outline_variant: blend(outline, surface, 0.35),
            // secondaryContainer：橙黄向背景压暗（深琥珀）
            secondary_container: blend(secondary, background, 0.72),
            on_secondary_container: blend(secondary, Color32::WHITE, 0.45),
            error: Color32::from_rgb(0xff, 0xb4, 0xab), // M3 dark error
        }
    } else {
        let background = argb_to_color32(tokens::LIGHT_BACKGROUND);
        let surface = argb_to_color32(tokens::LIGHT_SURFACE);
        let on_surface = argb_to_color32(tokens::LIGHT_ON_SURFACE);
        let outline = argb_to_color32(tokens::LIGHT_OUTLINE);
        Palette {
            dark: false,
            primary,
            on_primary: Color32::from_rgb(0x06, 0x2c, 0x30),
            primary_container: blend(primary, Color32::WHITE, 0.70),
            on_primary_container: blend(primary, Color32::BLACK, 0.55),
            secondary,
            tertiary,
            background,
            surface,
            surface_container: blend(surface, on_surface, 0.04),
            surface_container_high: blend(surface, on_surface, 0.08),
            on_surface,
            on_surface_variant: blend(on_surface, background, 0.40),
            outline,
            outline_variant: blend(outline, surface, 0.40),
            secondary_container: blend(secondary, Color32::WHITE, 0.72),
            on_secondary_container: blend(secondary, Color32::BLACK, 0.55),
            error: Color32::from_rgb(0xba, 0x1a, 0x1a), // M3 light error
        }
    }
}

/// 把 Material 3 令牌写进 egui 的 `Visuals` + `Style`（圆角/间距/字号/控件高度）。
pub fn apply_material_style(ctx: &Context, theme: Theme) {
    let dark = theme == Theme::Dark;
    let p = palette(dark);
    let radius_small = egui::Rounding::same(tokens::RADIUS_SMALL);
    let radius_medium = egui::Rounding::same(tokens::RADIUS_MEDIUM);

    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.dark_mode = dark;
    v.override_text_color = Some(p.on_surface);
    v.panel_fill = p.background;
    v.window_fill = p.surface;
    v.faint_bg_color = p.surface_container;
    v.extreme_bg_color = if dark {
        blend(p.surface, Color32::BLACK, 0.25)
    } else {
        blend(p.surface, Color32::BLACK, 0.04)
    };
    v.code_bg_color = p.surface_container_high;
    v.window_stroke = egui::Stroke::new(1.0_f32, p.outline_variant);
    v.window_rounding = radius_medium;
    v.menu_rounding = radius_small;
    v.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 2.0),
        blur: 6.0,
        spread: 0.0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 60),
    };
    v.popup_shadow = v.window_shadow;
    v.selection.bg_fill = p.primary.gamma_multiply(0.35);
    v.selection.stroke = egui::Stroke::new(1.0_f32, p.primary);
    v.hyperlink_color = p.primary;
    v.error_fg_color = p.error;
    v.warn_fg_color = p.secondary;

    // 控件视觉：卡片/按钮统一圆角，描边用 outlineVariant。
    let widgets = &mut v.widgets;
    widgets.noninteractive.bg_fill = p.surface;
    widgets.noninteractive.weak_bg_fill = p.surface;
    widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, p.outline_variant);
    widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, p.on_surface);
    widgets.noninteractive.rounding = radius_medium;

    widgets.inactive.bg_fill = p.surface_container;
    widgets.inactive.weak_bg_fill = p.surface_container;
    widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, p.outline_variant);
    widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, p.on_surface);
    widgets.inactive.rounding = radius_small;

    widgets.hovered.bg_fill = p.surface_container_high;
    widgets.hovered.weak_bg_fill = p.surface_container_high;
    widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, p.outline);
    widgets.hovered.fg_stroke = egui::Stroke::new(1.5_f32, p.on_surface);
    widgets.hovered.rounding = radius_small;

    widgets.active.bg_fill = p.primary_container;
    widgets.active.weak_bg_fill = p.primary_container;
    widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, p.primary);
    widgets.active.fg_stroke = egui::Stroke::new(1.5_f32, p.on_surface);
    widgets.active.rounding = radius_small;

    widgets.open.bg_fill = p.surface_container_high;
    widgets.open.weak_bg_fill = p.surface_container_high;
    widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, p.outline);
    widgets.open.fg_stroke = egui::Stroke::new(1.0_f32, p.on_surface);
    widgets.open.rounding = radius_small;

    ctx.set_visuals_of(theme, v);

    // 间距 + 字号阶梯（对齐 Flutter M3 TextTheme 与 AppTokens.controlHeight）。
    ctx.style_mut_of(theme, |style| {
        // 按钮 / 标签文字一律不可选中：避免按下拖动时进入文本选择状态、抢走点击，
        // 也避免按钮文字被拖蓝（阅读正文是自绘文字，不受此项影响）。
        style.interaction.selectable_labels = false;
        style.interaction.multi_widget_text_select = false;
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 8.0);
        style.spacing.interact_size = egui::vec2(tokens::CONTROL_HEIGHT, tokens::CONTROL_HEIGHT);
        style.spacing.slider_width = 140.0;
        style.spacing.icon_width = 18.0;
        style.spacing.icon_width_inner = 10.0;
        style.spacing.icon_spacing = 8.0;

        let prop = FontFamily::Proportional;
        let mut map = std::collections::BTreeMap::new();
        map.insert(
            TextStyle::Heading,
            FontId::new(tokens::FONT_HEADLINE_SMALL, prop.clone()),
        );
        map.insert(
            TextStyle::Body,
            FontId::new(tokens::FONT_BODY_MEDIUM, prop.clone()),
        );
        map.insert(
            TextStyle::Button,
            FontId::new(tokens::FONT_LABEL_LARGE, prop.clone()),
        );
        map.insert(
            TextStyle::Small,
            FontId::new(tokens::FONT_BODY_SMALL, prop.clone()),
        );
        map.insert(
            TextStyle::Monospace,
            FontId::new(tokens::FONT_BODY_SMALL, FontFamily::Monospace),
        );
        style.text_styles = map;
    });
}

/// 内置中文字体：用户提供的 MiSans Normal（完整 TTF，含常用汉字）。
///
/// 由 `include_bytes!` 编进二进制，Windows / Linux 均可用，**不再依赖系统字体目录**
/// —— 这修复了 egui 默认字体（Ubuntu-Light + NotoEmoji）不含 CJK 字形、中文显示成
/// 方块 / 空白的问题（尤其 Windows 上原先的 Linux 系统字体路径全部失效）。
///
/// 路径相对本文件（`crates/app/src/ui/theme.rs`）：
/// `../../assets/fonts/MiSans-Normal.ttf` -> `crates/app/assets/fonts/MiSans-Normal.ttf`
pub(crate) const CJK_FONT: &[u8] = include_bytes!("../../assets/fonts/MiSans-Normal.ttf");

/// 内置 MiSans L3 增量字体：覆盖 MiSans Normal 没有的 6 万多个扩展区汉字
/// （CJK 扩展 B 及以后，U+20000 起）。
///
/// 与 MiSans Normal 共存：在同一字体家族里 Normal 第一、L3 紧随其后，
/// 常用字先命中 Normal，Normal 没有的稀有字由 L3 回退补上。
pub(crate) const CJK_FONT_L3: &[u8] = include_bytes!("../../assets/fonts/MiSans-L3.ttf");

/// 构造带内置 CJK 字体的 `FontDefinitions`：
/// - `Proportional` 家族**首位**插入 `cjk`（正文 / 界面优先用中文字体），
///   其后是 `cjk_l3`（MiSans L3 增量字体，与 MiSans 共存按序回退）；
/// - `Monospace` 家族**末尾**追加 `cjk`、`cjk_l3`（等宽缺字时回退到中文）。
pub(crate) fn base_font_definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    defs.font_data
        .insert("cjk".to_owned(), FontData::from_static(CJK_FONT));
    defs.font_data
        .insert("cjk_l3".to_owned(), FontData::from_static(CJK_FONT_L3));
    let prop = defs.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "cjk".to_owned());
    prop.insert(1, "cjk_l3".to_owned());
    let mono = defs.families.entry(FontFamily::Monospace).or_default();
    mono.push("cjk".to_owned());
    mono.push("cjk_l3".to_owned());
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

/// 一次字体导入的结果。
pub struct FontImport {
    pub name: String,
    pub missing_common: bool,
}

/// 校验并安装一个 `.ttf/.otf` 到 `<data_root>/fonts`。
///
/// 先用 ab_glyph 解析，损坏文件不会进入字体目录；缺少“出/过”等常见字时保留导入，
/// 由 `apply_reader_font` 的内置 CJK 字体族负责回退补字。
pub fn install_font(data_root: &Path, source: &Path) -> Result<FontImport, String> {
    use ab_glyph::Font as _;

    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "字体文件名无效".to_string())?
        .to_string();
    let ext = source
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    if !matches!(ext.as_deref(), Some("ttf") | Some("otf")) {
        return Err("只支持 .ttf / .otf 字体文件".to_string());
    }
    let bytes = std::fs::read(source).map_err(|e| format!("读取字体失败：{e}"))?;
    let font = ab_glyph::FontArc::try_from_vec(bytes)
        .map_err(|e| format!("字体解析失败，未导入：{e}"))?;
    let missing_common = ['出', '过']
        .into_iter()
        .any(|ch| font.glyph_id(ch).0 == 0);
    let dir = data_root.join("fonts");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建字体目录失败：{e}"))?;
    let dest = dir.join(&name);
    std::fs::copy(source, &dest).map_err(|e| format!("导入字体失败：{e}"))?;
    Ok(FontImport {
        name,
        missing_common,
    })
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
    // 以内置 CJK 字体为基底：用户字体放 Proportional 首位，内置 cjk（MiSans Normal）
    // 与 cjk_l3（MiSans L3 增量）退居次席作为中文回退（用户字体缺字仍能补上）。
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
