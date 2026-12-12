//! Aa 设置面板：把 `ReaderPreferences` 的 **45 个字段全部接到 egui 控件**，外加
//! 「本书阅读模式」。按 Flutter 的 4 个分类做成可切换 Tab：
//!
//! - A 排版布局：字体 / 字号 / 字距 / 行距 / 段距 / 首行缩进 / 对齐 / 四边距
//! - B 阅读外观：主题 / 6 配色 + 自定义 / 4 自定义色 / 背景图 / 3 透明度 / 恢复默认外观
//! - C 阅读行为：阅读模式 / 11 信息开关 + 3 系统栏开关 / 6 槽位 / 方向 / 时间格式
//! - D 高级设置：常亮模式 / 无操作超时 / 恢复全部阅读设置
//!
//! 说明（近似，见 README §阶段2）：
//! - egui 无原生「两端对齐」，`TextAlignment::Justify` 仅以「撑满可用宽度 + 加粗」近似；
//! - 字体只「列出并尝试加载」，真正加载由 `theme::apply_reader_font` 做，失败回退并提示。

use egui::Ui;
use youmeng_core::palette::ReaderPaletteId;
use youmeng_core::prefs_ext::ReaderViewMode;
use youmeng_core::settings::{
    InfoSlot, ReaderPreferences, ScreenAwakeMode, ScreenOrientation, TextAlignment, ThemeMode,
    TimeDisplayMode,
};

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
    let mut changed = false;
    ui.heading("阅读设置");
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        for t in SettingsTab::ALL {
            if ui.selectable_label(*tab == t, t.label()).clicked() {
                *tab = t;
            }
        }
    });
    ui.separator();
    changed |= match *tab {
        SettingsTab::Layout => layout_tab(ui, prefs, fonts),
        SettingsTab::Appearance => appearance_tab(ui, prefs),
        SettingsTab::Behavior => behavior_tab(ui, prefs, view_mode),
        SettingsTab::Advanced => advanced_tab(ui, prefs),
    };
    changed
}

// ---------------------------------------------------------------- A 排版布局

fn layout_tab(ui: &mut Ui, p: &mut ReaderPreferences, fonts: &[String]) -> bool {
    let mut changed = false;

    // 字体下拉：系统默认 + 扫描到的字体文件名。
    ui.horizontal(|ui| {
        ui.label("字体");
        let current = p.font_id.clone().unwrap_or_else(|| "系统默认".to_string());
        egui::ComboBox::from_id_salt("font_combo")
            .selected_text(current)
            .width(180.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(p.font_id.is_none(), "系统默认")
                    .clicked()
                {
                    p.font_id = None;
                    changed = true;
                }
                for name in fonts {
                    let sel = p.font_id.as_deref() == Some(name.as_str());
                    if ui.selectable_label(sel, name).clicked() {
                        p.font_id = Some(name.clone());
                        changed = true;
                    }
                }
            });
    });
    if fonts.is_empty() {
        ui.small("（未在 fonts/ 目录发现 .ttf/.otf，可放入字体后重启扫描）");
    }

    changed |= slider_row(ui, "字号", &mut p.font_size, 12.0..=32.0, 0.5);
    changed |= slider_row(ui, "字距", &mut p.letter_spacing, -0.5..=1.0, 0.05);
    changed |= slider_row(ui, "行距", &mut p.line_height, 1.2..=2.4, 0.1);
    changed |= slider_row(ui, "段距", &mut p.paragraph_spacing, 0.0..=32.0, 1.0);
    changed |= slider_row(ui, "首行缩进", &mut p.first_line_indent, -2.0..=4.0, 0.5);

    ui.add_space(4.0);
    ui.label("正文对齐");
    ui.horizontal(|ui| {
        changed |= ui
            .selectable_value(&mut p.text_alignment, TextAlignment::Left, "左对齐")
            .changed();
        changed |= ui
            .selectable_value(&mut p.text_alignment, TextAlignment::Justify, "两端对齐")
            .changed();
    });
    if p.text_alignment == TextAlignment::Justify {
        ui.small("两端对齐为近似：egui 无原生 justify，按“撑满可用宽度 + 加粗”呈现。");
    }

    ui.add_space(6.0);
    ui.label("正文边距");
    changed |= slider_row(ui, "上边距", &mut p.padding_top, 0.0..=48.0, 1.0);
    changed |= slider_row(ui, "下边距", &mut p.padding_bottom, 0.0..=48.0, 1.0);
    changed |= slider_row(ui, "左边距", &mut p.padding_left, 0.0..=64.0, 1.0);
    changed |= slider_row(ui, "右边距", &mut p.padding_right, 0.0..=64.0, 1.0);

    changed
}

// ---------------------------------------------------------------- B 阅读外观

fn appearance_tab(ui: &mut Ui, p: &mut ReaderPreferences) -> bool {
    let mut changed = false;

    ui.label("主题模式");
    ui.horizontal(|ui| {
        changed |= ui
            .selectable_value(&mut p.theme_mode, ThemeMode::System, "跟随系统")
            .changed();
        changed |= ui
            .selectable_value(&mut p.theme_mode, ThemeMode::Light, "浅色")
            .changed();
        changed |= ui
            .selectable_value(&mut p.theme_mode, ThemeMode::Dark, "深色")
            .changed();
    });

    ui.add_space(4.0);
    ui.label("配色方案");
    ui.horizontal_wrapped(|ui| {
        for preset in ReaderPaletteId::presets() {
            if ui
                .selectable_label(p.palette_id == preset, preset.label())
                .clicked()
            {
                p.palette_id = preset;
                changed = true;
            }
        }
        if ui
            .selectable_label(p.palette_id == ReaderPaletteId::Custom, "自定义")
            .clicked()
        {
            p.palette_id = ReaderPaletteId::Custom;
            changed = true;
        }
    });

    ui.add_space(4.0);
    egui::CollapsingHeader::new("自定义颜色")
        .default_open(p.palette_id == ReaderPaletteId::Custom)
        .show(ui, |ui| {
            changed |= color_opt_row(ui, "浅色正文色", &mut p.light_text_color, 0xff1c1b1f);
            changed |= color_opt_row(ui, "浅色背景色", &mut p.light_bg_color, 0xfffffdf8);
            changed |= color_opt_row(ui, "深色正文色", &mut p.dark_text_color, 0xfff4f1ea);
            changed |= color_opt_row(ui, "深色背景色", &mut p.dark_bg_color, 0xff242424);
        });

    ui.add_space(4.0);
    ui.label("背景图");
    ui.horizontal(|ui| {
        let mut buf = p.background_image_path.clone().unwrap_or_default();
        let resp = ui.add(
            egui::TextEdit::singleline(&mut buf)
                .hint_text("背景图路径（留空为无）")
                .desired_width(180.0),
        );
        if resp.changed() {
            p.background_image_path = if buf.trim().is_empty() {
                None
            } else {
                Some(buf.clone())
            };
            changed = true;
        }
        if ui.button("清除").clicked() {
            p.background_image_path = None;
            changed = true;
        }
    });

    changed |= slider_row(ui, "背景图不透明度", &mut p.background_image_opacity, 0.0..=1.0, 0.05);
    changed |= slider_row(ui, "遮罩强度", &mut p.background_overlay_opacity, 0.0..=1.0, 0.05);
    changed |= slider_row(ui, "背景不透明度", &mut p.background_opacity, 0.0..=1.0, 0.05);

    ui.add_space(8.0);
    if ui.button("恢复默认外观").clicked() {
        restore_default_appearance(p);
        changed = true;
    }

    changed
}

// ---------------------------------------------------------------- C 阅读行为

fn behavior_tab(ui: &mut Ui, p: &mut ReaderPreferences, view_mode: &mut ReaderViewMode) -> bool {
    let mut changed = false;

    ui.label("阅读模式（本书）");
    ui.horizontal(|ui| {
        if ui
            .selectable_label(*view_mode == ReaderViewMode::Paged, "分页")
            .clicked()
        {
            *view_mode = ReaderViewMode::Paged;
        }
        if ui
            .selectable_label(*view_mode == ReaderViewMode::Scroll, "滚动")
            .clicked()
        {
            *view_mode = ReaderViewMode::Scroll;
        }
    });

    ui.add_space(4.0);
    ui.label("信息栏开关");
    changed |= check(ui, "顶部信息栏", &mut p.show_top_info_bar);
    changed |= check(ui, "底部信息栏", &mut p.show_bottom_info_bar);
    changed |= check(ui, "显示进度信息", &mut p.show_progress_info);
    changed |= check(ui, "显示章节信息", &mut p.show_chapter_info);
    changed |= check(ui, "显示章节进度", &mut p.show_chapter_progress_info);
    changed |= check(ui, "显示时钟", &mut p.show_clock_info);
    changed |= check(ui, "显示电量", &mut p.show_battery_info);
    changed |= check(ui, "显示全书进度", &mut p.show_whole_book_progress_info);
    changed |= check(ui, "顶部信息分隔线", &mut p.show_top_info_divider);
    changed |= check(ui, "底部信息分隔线", &mut p.show_bottom_info_divider);
    changed |= check(ui, "自动阅读极简信息", &mut p.show_auto_read_minimal_info);

    ui.add_space(4.0);
    ui.label("系统栏 / 留白");
    changed |= check(ui, "显示系统状态栏", &mut p.show_system_status_bar);
    changed |= check(ui, "隐藏导航栏", &mut p.hide_navigation_bar);
    changed |= check(ui, "延伸至挖孔区域", &mut p.extend_into_display_cutout);

    ui.add_space(6.0);
    ui.label("信息槽位");
    changed |= slot_row(ui, "章节信息", &mut p.chapter_info_slot);
    changed |= slot_row(ui, "章节进度", &mut p.chapter_progress_info_slot);
    changed |= slot_row(ui, "时钟", &mut p.clock_info_slot);
    changed |= slot_row(ui, "电量", &mut p.battery_info_slot);
    changed |= slot_row(ui, "全书进度", &mut p.whole_book_progress_info_slot);
    changed |= slot_row(ui, "分隔线", &mut p.info_divider_slot);

    ui.add_space(6.0);
    ui.label("屏幕方向（桌面端仅存不生效）");
    ui.horizontal_wrapped(|ui| {
        for (v, label) in [
            (ScreenOrientation::System, "跟随系统"),
            (ScreenOrientation::AutoRotate, "自动旋转"),
            (ScreenOrientation::Portrait, "锁定竖屏"),
            (ScreenOrientation::Landscape, "锁定横屏"),
        ] {
            changed |= ui.selectable_value(&mut p.screen_orientation, v, label).changed();
        }
    });

    ui.add_space(4.0);
    ui.label("时间显示");
    ui.horizontal(|ui| {
        for (v, label) in [
            (TimeDisplayMode::TwentyFour, "24 小时"),
            (TimeDisplayMode::Twelve, "12 小时"),
            (TimeDisplayMode::Hidden, "不显示"),
        ] {
            changed |= ui.selectable_value(&mut p.time_display_mode, v, label).changed();
        }
    });

    changed
}

// ---------------------------------------------------------------- D 高级设置

fn advanced_tab(ui: &mut Ui, p: &mut ReaderPreferences) -> bool {
    let mut changed = false;

    ui.label("屏幕常亮模式");
    ui.horizontal_wrapped(|ui| {
        for (v, label) in [
            (ScreenAwakeMode::FollowSystem, "跟随系统"),
            (ScreenAwakeMode::Smart, "智能常亮"),
            (ScreenAwakeMode::WhileReading, "阅读时常亮"),
        ] {
            changed |= ui.selectable_value(&mut p.screen_awake_mode, v, label).changed();
        }
    });

    let is_smart = p.screen_awake_mode == ScreenAwakeMode::Smart;
    ui.add_enabled_ui(is_smart, |ui| {
        ui.horizontal(|ui| {
            ui.label("无操作超时（智能模式）");
            egui::ComboBox::from_id_salt("awake_timeout_combo")
                .selected_text(format!("{} 分钟", p.screen_awake_inactivity_minutes))
                .show_ui(ui, |ui| {
                    for m in [15u32, 30, 60] {
                        changed |= ui
                            .selectable_value(
                                &mut p.screen_awake_inactivity_minutes,
                                m,
                                format!("{m} 分钟"),
                            )
                            .changed();
                    }
                });
        });
    });

    ui.add_space(10.0);
    if ui.button("恢复全部阅读设置").clicked() {
        *p = ReaderPreferences::default();
        changed = true;
    }

    changed
}

// ---------------------------------------------------------------- 小工具

fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f64,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed = ui
            .add(egui::Slider::new(value, range).step_by(step))
            .changed();
    });
    changed
}

fn check(ui: &mut Ui, label: &str, v: &mut bool) -> bool {
    ui.checkbox(v, label).changed()
}

fn slot_row(ui: &mut Ui, label: &str, slot: &mut InfoSlot) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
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

fn color_opt_row(ui: &mut Ui, label: &str, slot: &mut Option<u32>, fallback: u32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut on = slot.is_some();
        if ui.checkbox(&mut on, label).changed() {
            *slot = if on { Some(fallback) } else { None };
            changed = true;
        }
        if let Some(v) = slot.as_mut() {
            let mut c = super::theme::argb_to_color32(*v);
            if ui.color_edit_button_srgba(&mut c).changed() {
                *v = super::theme::color32_to_argb(c);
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
