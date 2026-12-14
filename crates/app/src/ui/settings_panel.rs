//! Aa 设置面板：把 `ReaderPreferences` 的 **45 个字段全部接到 egui 控件**，外加
//! 「本书阅读模式」。按 Flutter 的 4 个分类做成可切换 Tab：
//!
//! - A 排版布局：字体 / 字号 / 字距 / 行距 / 段距 / 首行缩进 / 对齐 / 四边距
//! - B 阅读外观：主题 / 6 配色 + 自定义 / 4 自定义色 / 背景图 / 3 透明度 / 恢复默认外观
//! - C 阅读行为：阅读模式 / 11 信息开关 + 3 系统栏开关 / 6 槽位 / 方向 / 时间格式
//! - D 高级设置：常亮模式 / 无操作超时 / 恢复全部阅读设置
//!
//! 视觉对齐 Flutter `reader_chrome.dart` 的 Aa 面板：分组标题（primary 小字）、
//! Card 包裹的 Item 行、Material Switch、Slider 行、SegmentedButton（选中填充 primary）。

use egui::{RichText, Ui};
use youmeng_core::palette::ReaderPaletteId;
use youmeng_core::prefs_ext::ReaderViewMode;
use youmeng_core::settings::{
    InfoSlot, ReaderPreferences, ScreenAwakeMode, ScreenOrientation, TextAlignment, ThemeMode,
    TimeDisplayMode,
};

use super::theme::{self, tokens, Palette};
use super::widgets;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Layout,
    Appearance,
    Behavior,
    Advanced,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 4] = [
        SettingsTab::Layout,
        SettingsTab::Appearance,
        SettingsTab::Behavior,
        SettingsTab::Advanced,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Layout => "排版布局",
            SettingsTab::Appearance => "阅读外观",
            SettingsTab::Behavior => "阅读行为",
            SettingsTab::Advanced => "高级设置",
        }
    }
}

const SLOTS: [InfoSlot; 6] = [
    InfoSlot::TopLeft,
    InfoSlot::TopCenter,
    InfoSlot::TopRight,
    InfoSlot::BottomLeft,
    InfoSlot::BottomCenter,
    InfoSlot::BottomRight,
];

/// 渲染 Aa 面板；返回 `ReaderPreferences` 是否发生任何更改。
pub fn show(
    ui: &mut Ui,
    prefs: &mut ReaderPreferences,
    tab: &mut SettingsTab,
    view_mode: &mut ReaderViewMode,
    fonts: &[String],
) -> bool {
    let p = theme::current_palette(ui.ctx());
    let mut changed = false;
    ui.add_space(4.0);
    ui.label(
        RichText::new("阅读设置")
            .size(tokens::FONT_TITLE_LARGE)
            .strong()
            .color(p.on_surface),
    );
    ui.add_space(8.0);

    // Tab 选择：SegmentedButton 风格（4 分段）。
    let labels: Vec<&str> = SettingsTab::ALL.iter().map(|t| t.label()).collect();
    let mut idx = SettingsTab::ALL.iter().position(|t| t == tab).unwrap_or(0);
    if widgets::segmented(ui, &p, &labels, &mut idx) {
        *tab = SettingsTab::ALL[idx];
    }
    ui.add_space(10.0);
    widgets::divider(ui, &p);
    ui.add_space(8.0);

    changed |= match *tab {
        SettingsTab::Layout => layout_tab(ui, &p, prefs, fonts),
        SettingsTab::Appearance => appearance_tab(ui, &p, prefs),
        SettingsTab::Behavior => behavior_tab(ui, &p, prefs, view_mode),
        SettingsTab::Advanced => advanced_tab(ui, &p, prefs),
    };
    changed
}

// ---------------------------------------------------------------- A 排版布局

fn layout_tab(ui: &mut Ui, p: &Palette, prefs: &mut ReaderPreferences, fonts: &[String]) -> bool {
    let mut changed = false;
    widgets::section_label(ui, p, "字体");
    widgets::card(ui, p, |ui| {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("字体")
                    .size(tokens::FONT_BODY_MEDIUM)
                    .color(p.on_surface),
            );
            let current = prefs.font_id.clone().unwrap_or_else(|| "系统默认".to_string());
            egui::ComboBox::from_id_salt("font_combo")
                .selected_text(current)
                .width(180.0)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(prefs.font_id.is_none(), "系统默认").clicked() {
                        prefs.font_id = None;
                        changed = true;
                    }
                    for name in fonts {
                        let sel = prefs.font_id.as_deref() == Some(name.as_str());
                        if ui.selectable_label(sel, name).clicked() {
                            prefs.font_id = Some(name.clone());
                            changed = true;
                        }
                    }
                });
        });
        if fonts.is_empty() {
            ui.label(
                RichText::new("（未在 fonts/ 目录发现 .ttf/.otf，可放入字体后重启扫描）")
                    .size(tokens::FONT_BODY_SMALL)
                    .color(p.on_surface_variant),
            );
        }
        ui.add_space(6.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "字号与间距");
    widgets::card(ui, p, |ui| {
        ui.add_space(6.0);
        changed |= slider_row(ui, p, "字号", &mut prefs.font_size, 12.0..=32.0, 0.5);
        changed |= slider_row(ui, p, "字距", &mut prefs.letter_spacing, -0.5..=1.0, 0.05);
        changed |= slider_row(ui, p, "行距", &mut prefs.line_height, 1.2..=2.4, 0.1);
        changed |= slider_row(ui, p, "段距", &mut prefs.paragraph_spacing, 0.0..=32.0, 1.0);
        changed |= slider_row(ui, p, "首行缩进", &mut prefs.first_line_indent, -2.0..=4.0, 0.5);
        ui.add_space(6.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "正文对齐");
    widgets::card(ui, p, |ui| {
        ui.add_space(8.0);
        changed |= enum_segmented(
            ui,
            p,
            &[
                (TextAlignment::Left, "左对齐"),
                (TextAlignment::Justify, "两端对齐"),
            ],
            &mut prefs.text_alignment,
        );
        if prefs.text_alignment == TextAlignment::Justify {
            ui.add_space(4.0);
            ui.label(
                RichText::new("两端对齐为近似：egui 无原生 justify，按“撑满可用宽度 + 加粗”呈现。")
                    .size(tokens::FONT_BODY_SMALL)
                    .color(p.on_surface_variant),
            );
        }
        ui.add_space(8.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "正文边距");
    widgets::card(ui, p, |ui| {
        ui.add_space(6.0);
        changed |= slider_row(ui, p, "上边距", &mut prefs.padding_top, 0.0..=48.0, 1.0);
        changed |= slider_row(ui, p, "下边距", &mut prefs.padding_bottom, 0.0..=48.0, 1.0);
        changed |= slider_row(ui, p, "左边距", &mut prefs.padding_left, 0.0..=64.0, 1.0);
        changed |= slider_row(ui, p, "右边距", &mut prefs.padding_right, 0.0..=64.0, 1.0);
        ui.add_space(6.0);
    });

    changed
}

// ---------------------------------------------------------------- B 阅读外观

fn appearance_tab(ui: &mut Ui, p: &Palette, prefs: &mut ReaderPreferences) -> bool {
    let mut changed = false;

    widgets::section_label(ui, p, "主题模式");
    widgets::card(ui, p, |ui| {
        ui.add_space(8.0);
        changed |= enum_segmented(
            ui,
            p,
            &[
                (ThemeMode::System, "跟随系统"),
                (ThemeMode::Light, "浅色"),
                (ThemeMode::Dark, "深色"),
            ],
            &mut prefs.theme_mode,
        );
        ui.add_space(8.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "配色方案");
    widgets::card(ui, p, |ui| {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for preset in ReaderPaletteId::presets() {
                if ui
                    .selectable_label(prefs.palette_id == preset, preset.label())
                    .clicked()
                {
                    prefs.palette_id = preset;
                    changed = true;
                }
            }
            if ui
                .selectable_label(prefs.palette_id == ReaderPaletteId::Custom, "自定义")
                .clicked()
            {
                prefs.palette_id = ReaderPaletteId::Custom;
                changed = true;
            }
        });
        ui.add_space(6.0);
    });

    ui.add_space(12.0);
    widgets::card(ui, p, |ui| {
        egui::CollapsingHeader::new("自定义颜色")
            .default_open(prefs.palette_id == ReaderPaletteId::Custom)
            .show(ui, |ui| {
                changed |= color_opt_row(ui, p, "浅色正文色", &mut prefs.light_text_color, 0xff1c1b1f);
                changed |= color_opt_row(ui, p, "浅色背景色", &mut prefs.light_bg_color, 0xfffffdf8);
                changed |= color_opt_row(ui, p, "深色正文色", &mut prefs.dark_text_color, 0xfff4f1ea);
                changed |= color_opt_row(ui, p, "深色背景色", &mut prefs.dark_bg_color, 0xff242424);
            });
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "背景图");
    widgets::card(ui, p, |ui| {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mut buf = prefs.background_image_path.clone().unwrap_or_default();
            let resp = ui.add(
                egui::TextEdit::singleline(&mut buf)
                    .hint_text("背景图路径（留空为无）")
                    .desired_width(180.0),
            );
            if resp.changed() {
                prefs.background_image_path = if buf.trim().is_empty() {
                    None
                } else {
                    Some(buf.clone())
                };
                changed = true;
            }
            if widgets::outlined_button(ui, p, "清除").clicked() {
                prefs.background_image_path = None;
                changed = true;
            }
        });
        ui.add_space(4.0);
        changed |= slider_row(ui, p, "背景图不透明度", &mut prefs.background_image_opacity, 0.0..=1.0, 0.05);
        changed |= slider_row(ui, p, "遮罩强度", &mut prefs.background_overlay_opacity, 0.0..=1.0, 0.05);
        changed |= slider_row(ui, p, "背景不透明度", &mut prefs.background_opacity, 0.0..=1.0, 0.05);
        ui.add_space(6.0);
    });

    ui.add_space(12.0);
    if widgets::filled_button(ui, p, "恢复默认外观").clicked() {
        restore_default_appearance(prefs);
        changed = true;
    }

    changed
}

// ---------------------------------------------------------------- C 阅读行为

fn behavior_tab(
    ui: &mut Ui,
    p: &Palette,
    prefs: &mut ReaderPreferences,
    view_mode: &mut ReaderViewMode,
) -> bool {
    let mut changed = false;

    widgets::section_label(ui, p, "自动阅读方式");
    widgets::card(ui, p, |ui| {
        ui.add_space(8.0);
        changed |= enum_segmented(
            ui,
            p,
            &[
                (ReaderViewMode::Paged, "定时翻页"),
                (ReaderViewMode::Scroll, "连续滚动"),
            ],
            view_mode,
        );
        ui.add_space(8.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "信息栏开关");
    widgets::card(ui, p, |ui| {
        ui.add_space(4.0);
        changed |= switch_row(ui, p, "顶部信息栏", &mut prefs.show_top_info_bar);
        changed |= switch_row(ui, p, "底部信息栏", &mut prefs.show_bottom_info_bar);
        changed |= switch_row(ui, p, "显示进度信息", &mut prefs.show_progress_info);
        changed |= switch_row(ui, p, "显示章节信息", &mut prefs.show_chapter_info);
        changed |= switch_row(ui, p, "显示章节进度", &mut prefs.show_chapter_progress_info);
        changed |= switch_row(ui, p, "显示时钟", &mut prefs.show_clock_info);
        changed |= switch_row(ui, p, "显示电量", &mut prefs.show_battery_info);
        changed |= switch_row(ui, p, "显示全书进度", &mut prefs.show_whole_book_progress_info);
        changed |= switch_row(ui, p, "顶部信息分隔线", &mut prefs.show_top_info_divider);
        changed |= switch_row(ui, p, "底部信息分隔线", &mut prefs.show_bottom_info_divider);
        changed |= switch_row(ui, p, "自动阅读极简信息", &mut prefs.show_auto_read_minimal_info);
        ui.add_space(4.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "系统栏 / 留白");
    widgets::card(ui, p, |ui| {
        ui.add_space(4.0);
        changed |= switch_row(ui, p, "显示系统状态栏", &mut prefs.show_system_status_bar);
        changed |= switch_row(ui, p, "隐藏导航栏", &mut prefs.hide_navigation_bar);
        changed |= switch_row(ui, p, "延伸至挖孔区域", &mut prefs.extend_into_display_cutout);
        ui.add_space(4.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "信息槽位");
    widgets::card(ui, p, |ui| {
        ui.add_space(4.0);
        changed |= slot_row(ui, p, "章节信息", &mut prefs.chapter_info_slot);
        changed |= slot_row(ui, p, "章节进度", &mut prefs.chapter_progress_info_slot);
        changed |= slot_row(ui, p, "时钟", &mut prefs.clock_info_slot);
        changed |= slot_row(ui, p, "电量", &mut prefs.battery_info_slot);
        changed |= slot_row(ui, p, "全书进度", &mut prefs.whole_book_progress_info_slot);
        changed |= slot_row(ui, p, "分隔线", &mut prefs.info_divider_slot);
        ui.add_space(4.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "屏幕方向（桌面端仅存不生效）");
    widgets::card(ui, p, |ui| {
        ui.add_space(8.0);
        changed |= enum_segmented(
            ui,
            p,
            &[
                (ScreenOrientation::System, "系统"),
                (ScreenOrientation::AutoRotate, "自动"),
                (ScreenOrientation::Portrait, "竖屏"),
                (ScreenOrientation::Landscape, "横屏"),
            ],
            &mut prefs.screen_orientation,
        );
        ui.add_space(8.0);
    });

    ui.add_space(12.0);
    widgets::section_label(ui, p, "时间显示");
    widgets::card(ui, p, |ui| {
        ui.add_space(8.0);
        changed |= enum_segmented(
            ui,
            p,
            &[
                (TimeDisplayMode::TwentyFour, "24 小时"),
                (TimeDisplayMode::Twelve, "12 小时"),
                (TimeDisplayMode::Hidden, "不显示"),
            ],
            &mut prefs.time_display_mode,
        );
        ui.add_space(8.0);
    });

    changed
}

// ---------------------------------------------------------------- D 高级设置

fn advanced_tab(ui: &mut Ui, p: &Palette, prefs: &mut ReaderPreferences) -> bool {
    let mut changed = false;

    widgets::section_label(ui, p, "屏幕常亮模式");
    widgets::card(ui, p, |ui| {
        ui.add_space(8.0);
        changed |= enum_segmented(
            ui,
            p,
            &[
                (ScreenAwakeMode::FollowSystem, "跟随系统"),
                (ScreenAwakeMode::Smart, "智能常亮"),
                (ScreenAwakeMode::WhileReading, "阅读时常亮"),
            ],
            &mut prefs.screen_awake_mode,
        );
        let is_smart = prefs.screen_awake_mode == ScreenAwakeMode::Smart;
        ui.add_space(8.0);
        ui.add_enabled_ui(is_smart, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("无操作超时（智能模式）")
                        .size(tokens::FONT_BODY_MEDIUM)
                        .color(p.on_surface),
                );
                egui::ComboBox::from_id_salt("awake_timeout_combo")
                    .selected_text(format!("{} 分钟", prefs.screen_awake_inactivity_minutes))
                    .show_ui(ui, |ui| {
                        for m in [15u32, 30, 60] {
                            changed |= ui
                                .selectable_value(
                                    &mut prefs.screen_awake_inactivity_minutes,
                                    m,
                                    format!("{m} 分钟"),
                                )
                                .changed();
                        }
                    });
            });
        });
        ui.add_space(6.0);
    });

    ui.add_space(16.0);
    if widgets::filled_button(ui, p, "恢复全部阅读设置").clicked() {
        *prefs = ReaderPreferences::default();
        changed = true;
    }

    changed
}

// ---------------------------------------------------------------- 小工具

fn slider_row(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
) -> bool {
    widgets::slider_row(ui, p, "", label, value, range, step, "")
}

fn switch_row(ui: &mut Ui, p: &Palette, label: &str, v: &mut bool) -> bool {
    widgets::switch_row(ui, p, label, v)
}

/// 通用枚举分段选择：把 `&mut T` 映射到等宽分段按钮组。
fn enum_segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    p: &Palette,
    options: &[(T, &str)],
    cur: &mut T,
) -> bool {
    let labels: Vec<&str> = options.iter().map(|(_, l)| *l).collect();
    let mut idx = options.iter().position(|(v, _)| *v == *cur).unwrap_or(0);
    if widgets::segmented(ui, p, &labels, &mut idx) {
        *cur = options[idx].0;
        return true;
    }
    false
}

fn slot_row(ui: &mut Ui, p: &Palette, label: &str, slot: &mut InfoSlot) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized(
            egui::vec2(120.0, 24.0),
            egui::Label::new(
                RichText::new(label)
                    .size(tokens::FONT_BODY_MEDIUM)
                    .color(p.on_surface),
            ),
        );
        egui::ComboBox::from_id_salt(format!("slot_{label}"))
            .selected_text(slot_label(*slot))
            .show_ui(ui, |ui| {
                for s in SLOTS {
                    changed |= ui.selectable_value(slot, s, slot_label(s)).changed();
                }
            });
    });
    changed
}

fn slot_label(s: InfoSlot) -> &'static str {
    match s {
        InfoSlot::TopLeft => "左上",
        InfoSlot::TopCenter => "中上",
        InfoSlot::TopRight => "右上",
        InfoSlot::BottomLeft => "左下",
        InfoSlot::BottomCenter => "中下",
        InfoSlot::BottomRight => "右下",
    }
}

fn color_opt_row(ui: &mut Ui, p: &Palette, label: &str, slot: &mut Option<u32>, fallback: u32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut on = slot.is_some();
        if widgets::switch_row(ui, p, label, &mut on) {
            *slot = if on { Some(fallback) } else { None };
            changed = true;
        }
        if let Some(v) = slot.as_mut() {
            let mut c = theme::argb_to_color32(*v);
            if ui.color_edit_button_srgba(&mut c).changed() {
                *v = theme::color32_to_argb(c);
                changed = true;
            }
        }
    });
    changed
}

/// 「恢复默认外观」：只重置外观相关字段，保留排版/行为/高级。
fn restore_default_appearance(p: &mut ReaderPreferences) {
    let d = ReaderPreferences::default();
    p.theme_mode = d.theme_mode;
    p.palette_id = d.palette_id;
    p.light_text_color = d.light_text_color;
    p.light_bg_color = d.light_bg_color;
    p.dark_text_color = d.dark_text_color;
    p.dark_bg_color = d.dark_bg_color;
    p.background_image_path = d.background_image_path;
    p.background_opacity = d.background_opacity;
    p.background_image_opacity = d.background_image_opacity;
    p.background_overlay_opacity = d.background_overlay_opacity;
}
