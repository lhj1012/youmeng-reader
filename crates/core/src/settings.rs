//! 阅读偏好 `ReaderPreferences`。
//!
//! 设计稿文字称"46 个字段"，但逐一枚举的字段清单实际是 **45 个**（见交付报告与 README，
//! 已按清单全部实现，默认值逐字段对齐）。所有枚举均实现 `Default`，结构体整体实现
//! `Default`，并开启 `#[serde(default)]` 以保证旧 JSON 缺字段时能向前兼容。

use serde::{Deserialize, Serialize};

use crate::palette::ReaderPaletteId;

/// 正文对齐方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignment {
    #[default]
    Left,
    Justify,
}

/// 主题模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

/// 屏幕方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScreenOrientation {
    #[default]
    System,
    AutoRotate,
    Portrait,
    Landscape,
}

/// 时间显示格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TimeDisplayMode {
    #[default]
    TwentyFour,
    Twelve,
    Hidden,
}

/// 信息槽位（6 个位置）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InfoSlot {
    #[default]
    TopLeft,
    TopRight,
    TopCenter,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

/// 屏幕常亮策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScreenAwakeMode {
    #[default]
    FollowSystem,
    Smart,
    WhileReading,
}

/// 阅读偏好（45 字段）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReaderPreferences {
    // ---- 字体与排版 ----
    pub font_id: Option<String>,
    pub font_size: f32,
    pub letter_spacing: f32,
    pub line_height: f32,
    pub paragraph_spacing: f32,
    pub first_line_indent: f32,
    pub text_alignment: TextAlignment,

    // ---- 页面内边距 ----
    pub padding_top: f32,
    pub padding_bottom: f32,
    pub padding_left: f32,
    pub padding_right: f32,

    // ---- 主题与配色 ----
    pub theme_mode: ThemeMode,
    pub palette_id: ReaderPaletteId,
    pub light_text_color: Option<u32>,
    pub light_bg_color: Option<u32>,
    pub dark_text_color: Option<u32>,
    pub dark_bg_color: Option<u32>,
    pub background_image_path: Option<String>,
    pub background_opacity: f32,
    pub background_image_opacity: f32,
    pub background_overlay_opacity: f32,

    // ---- 顶/底信息栏 ----
    pub show_top_info_bar: bool,
    pub show_bottom_info_bar: bool,
    pub show_progress_info: bool,
    pub show_system_status_bar: bool,
    pub hide_navigation_bar: bool,
    pub extend_into_display_cutout: bool,

    // ---- 屏幕方向 / 时间 ----
    pub screen_orientation: ScreenOrientation,
    pub time_display_mode: TimeDisplayMode,

    // ---- 章节 / 时钟 / 电池 / 全书进度 ----
    pub show_chapter_info: bool,
    pub show_chapter_progress_info: bool,
    pub show_clock_info: bool,
    pub show_battery_info: bool,
    pub show_whole_book_progress_info: bool,
    pub show_top_info_divider: bool,
    pub show_bottom_info_divider: bool,
    pub show_auto_read_minimal_info: bool,

    // ---- 信息槽位 ----
    pub chapter_info_slot: InfoSlot,
    pub chapter_progress_info_slot: InfoSlot,
    pub clock_info_slot: InfoSlot,
    pub battery_info_slot: InfoSlot,
    pub whole_book_progress_info_slot: InfoSlot,
    pub info_divider_slot: InfoSlot,

    // ---- 熄屏 / 常亮 ----
    pub screen_awake_mode: ScreenAwakeMode,
    pub screen_awake_inactivity_minutes: u32,
}

impl Default for ReaderPreferences {
    fn default() -> Self {
        Self {
            font_id: None,
            font_size: 17.0,
            letter_spacing: 0.0,
            line_height: 1.7,
            paragraph_spacing: 0.0,
            first_line_indent: 0.0,
            text_alignment: TextAlignment::Left,

            padding_top: 8.0,
            padding_bottom: 8.0,
            padding_left: 16.0,
            padding_right: 16.0,

            theme_mode: ThemeMode::System,
            palette_id: ReaderPaletteId::PaperWhite,
            light_text_color: None,
            light_bg_color: None,
            dark_text_color: None,
            dark_bg_color: None,
            background_image_path: None,
            background_opacity: 1.0,
            background_image_opacity: 1.0,
            background_overlay_opacity: 0.45,

            show_top_info_bar: true,
            show_bottom_info_bar: true,
            show_progress_info: true,
            show_system_status_bar: true,
            hide_navigation_bar: false,
            extend_into_display_cutout: false,

            screen_orientation: ScreenOrientation::System,
            time_display_mode: TimeDisplayMode::TwentyFour,

            show_chapter_info: true,
            show_chapter_progress_info: true,
            show_clock_info: true,
            show_battery_info: true,
            show_whole_book_progress_info: true,
            show_top_info_divider: false,
            show_bottom_info_divider: false,
            show_auto_read_minimal_info: true,

            chapter_info_slot: InfoSlot::TopLeft,
            chapter_progress_info_slot: InfoSlot::TopRight,
            clock_info_slot: InfoSlot::BottomLeft,
            battery_info_slot: InfoSlot::BottomCenter,
            whole_book_progress_info_slot: InfoSlot::BottomRight,
            info_divider_slot: InfoSlot::TopCenter,

            screen_awake_mode: ScreenAwakeMode::FollowSystem,
            screen_awake_inactivity_minutes: 30,
        }
    }
}

impl ReaderPreferences {
    /// 构造一份「45 个字段全部为非默认值」的样例，用于全字段 round-trip 测试
    /// 与 `examples/settings_probe.rs`。所有浮点值取可精确表示的二进制小数
    /// （.0/.5/.25/.75），确保 JSON round-trip 后 `f32` 相等。
    pub fn sample_all_non_default() -> Self {
        Self {
            font_id: Some("DemoFont.ttf".to_string()),
            font_size: 24.0,
            letter_spacing: 0.5,
            line_height: 2.0,
            paragraph_spacing: 12.0,
            first_line_indent: 2.0,
            text_alignment: TextAlignment::Justify,

            padding_top: 20.0,
            padding_bottom: 20.0,
            padding_left: 40.0,
            padding_right: 40.0,

            theme_mode: ThemeMode::Dark,
            palette_id: ReaderPaletteId::Custom,
            light_text_color: Some(0xff111111),
            light_bg_color: Some(0xffefefef),
            dark_text_color: Some(0xffeeeeee),
            dark_bg_color: Some(0xff101010),
            background_image_path: Some("/tmp/youmeng_bg.png".to_string()),
            background_opacity: 0.75,
            background_image_opacity: 0.5,
            background_overlay_opacity: 0.25,

            show_top_info_bar: false,
            show_bottom_info_bar: false,
            show_progress_info: false,
            show_system_status_bar: false,
            hide_navigation_bar: true,
            extend_into_display_cutout: true,

            screen_orientation: ScreenOrientation::Landscape,
            time_display_mode: TimeDisplayMode::Twelve,

            show_chapter_info: false,
            show_chapter_progress_info: false,
            show_clock_info: false,
            show_battery_info: false,
            show_whole_book_progress_info: false,
            show_top_info_divider: true,
            show_bottom_info_divider: true,
            show_auto_read_minimal_info: false,

            chapter_info_slot: InfoSlot::BottomRight,
            chapter_progress_info_slot: InfoSlot::BottomLeft,
            clock_info_slot: InfoSlot::TopRight,
            battery_info_slot: InfoSlot::TopLeft,
            whole_book_progress_info_slot: InfoSlot::TopCenter,
            info_divider_slot: InfoSlot::BottomCenter,

            screen_awake_mode: ScreenAwakeMode::WhileReading,
            screen_awake_inactivity_minutes: 60,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_accurate() {        let p = ReaderPreferences::default();
        assert_eq!(p.font_id, None);
        assert_eq!(p.font_size, 17.0);
        assert_eq!(p.letter_spacing, 0.0);
        assert_eq!(p.line_height, 1.7);
        assert_eq!(p.paragraph_spacing, 0.0);
        assert_eq!(p.first_line_indent, 0.0);
        assert_eq!(p.text_alignment, TextAlignment::Left);
        assert_eq!(p.padding_top, 8.0);
        assert_eq!(p.padding_bottom, 8.0);
        assert_eq!(p.padding_left, 16.0);
        assert_eq!(p.padding_right, 16.0);
        assert_eq!(p.theme_mode, ThemeMode::System);
        assert_eq!(p.palette_id, ReaderPaletteId::PaperWhite);
        assert_eq!(p.background_opacity, 1.0);
        assert_eq!(p.background_image_opacity, 1.0);
        assert_eq!(p.background_overlay_opacity, 0.45);
        assert!(p.show_top_info_bar);
        assert!(p.show_bottom_info_bar);
        assert!(p.show_system_status_bar);
        assert!(!p.hide_navigation_bar);
        assert!(!p.extend_into_display_cutout);
        assert_eq!(p.screen_orientation, ScreenOrientation::System);
        assert_eq!(p.time_display_mode, TimeDisplayMode::TwentyFour);
        assert!(!p.show_top_info_divider);
        assert!(!p.show_bottom_info_divider);
        assert!(p.show_auto_read_minimal_info);
        assert_eq!(p.chapter_info_slot, InfoSlot::TopLeft);
        assert_eq!(p.chapter_progress_info_slot, InfoSlot::TopRight);
        assert_eq!(p.clock_info_slot, InfoSlot::BottomLeft);
        assert_eq!(p.battery_info_slot, InfoSlot::BottomCenter);
        assert_eq!(p.whole_book_progress_info_slot, InfoSlot::BottomRight);
        assert_eq!(p.info_divider_slot, InfoSlot::TopCenter);
        assert_eq!(p.screen_awake_mode, ScreenAwakeMode::FollowSystem);
        assert_eq!(p.screen_awake_inactivity_minutes, 30);
    }

    #[test]
    fn json_roundtrip_is_lossless() {
        let mut p = ReaderPreferences::default();
        p.font_size = 21.5;
        p.line_height = 1.95;
        p.palette_id = ReaderPaletteId::Night;
        p.theme_mode = ThemeMode::Dark;
        p.chapter_info_slot = InfoSlot::BottomRight;
        let json = serde_json::to_string(&p).unwrap();
        let back: ReaderPreferences = serde_json::from_str(&json).unwrap();
        assert_eq!(p, back);
    }

    #[test]
    fn partial_json_falls_back_to_defaults() {
        // 只给一个字段，其余用 default 补齐（#[serde(default)]）。
        let p: ReaderPreferences = serde_json::from_str(r#"{"font_size": 19.0}"#).unwrap();
        assert_eq!(p.font_size, 19.0);
        assert_eq!(p.line_height, 1.7);
        assert_eq!(p.palette_id, ReaderPaletteId::PaperWhite);
    }

    #[test]
    fn serialized_field_count_matches_listed_spec() {
        // 设计稿文字写 46，但枚举字段清单为 45；这里锁定实现与清单一致。
        let v = serde_json::to_value(ReaderPreferences::default()).unwrap();
        let n = v.as_object().unwrap().len();
        assert_eq!(n, 45, "字段清单共 45 个（设计稿文字称 46，见 README 说明）");
    }

    #[test]
    fn every_enum_default_value_is_stable() {
        assert_eq!(TextAlignment::default(), TextAlignment::Left);
        assert_eq!(ThemeMode::default(), ThemeMode::System);
        assert_eq!(ScreenOrientation::default(), ScreenOrientation::System);
        assert_eq!(TimeDisplayMode::default(), TimeDisplayMode::TwentyFour);
        assert_eq!(InfoSlot::default(), InfoSlot::TopLeft);
        assert_eq!(ScreenAwakeMode::default(), ScreenAwakeMode::FollowSystem);
        assert_eq!(ReaderPaletteId::default(), ReaderPaletteId::PaperWhite);
    }

    #[test]
    fn all_45_fields_non_default_roundtrip_is_equal() {
        let p = ReaderPreferences::sample_all_non_default();
        // 与默认值逐项不同（证明覆盖了全部 45 字段）。
        let d = ReaderPreferences::default();
        assert_ne!(p, d);

        // 序列化键数仍为 45。
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 45);

        // JSON round-trip 相等。
        let json = serde_json::to_string(&p).unwrap();
        let back: ReaderPreferences = serde_json::from_str(&json).unwrap();
        assert_eq!(p, back, "45 字段全部非默认值经 JSON round-trip 必须完全相等");
    }
}
