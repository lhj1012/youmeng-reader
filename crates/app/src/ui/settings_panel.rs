//! Aa 设置面板：实时接上会触发布局变化的项（字号/行距/段距/首行缩进/边距/
//! 对齐/主题/配色）。其余字段已存在结构体内，UI 暂不全接（见 README）。

use egui::Ui;
use xaocen_core::palette::ReaderPaletteId;
use xaocen_core::settings::{ReaderPreferences, TextAlignment, ThemeMode};

/// 返回是否发生更改。
pub fn show(ui: &mut Ui, prefs: &mut ReaderPreferences) -> bool {
    let mut changed = false;

    ui.heading("阅读设置");
    ui.add_space(4.0);

    egui::Grid::new("aa_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("字号");
            changed |= ui
                .add(egui::Slider::new(&mut prefs.font_size, 12.0..=32.0))
                .changed();
            ui.end_row();

            ui.label("行距");
            changed |= ui
                .add(egui::Slider::new(&mut prefs.line_height, 1.2..=2.4))
                .changed();
            ui.end_row();

            ui.label("段距");
            changed |= ui
                .add(egui::Slider::new(&mut prefs.paragraph_spacing, 0.0..=32.0))
                .changed();
            ui.end_row();

            ui.label("首行缩进");
            changed |= ui
                .add(egui::Slider::new(&mut prefs.first_line_indent, -2.0..=4.0))
                .changed();
            ui.end_row();

            ui.label("上边距");
            changed |= ui
                .add(egui::Slider::new(&mut prefs.padding_top, 0.0..=48.0))
                .changed();
            ui.end_row();

            ui.label("下边距");
            changed |= ui
                .add(egui::Slider::new(&mut prefs.padding_bottom, 0.0..=48.0))
                .changed();
            ui.end_row();

            ui.label("左边距");
            changed |= ui
                .add(egui::Slider::new(&mut prefs.padding_left, 0.0..=64.0))
                .changed();
            ui.end_row();

            ui.label("右边距");
            changed |= ui
                .add(egui::Slider::new(&mut prefs.padding_right, 0.0..=64.0))
                .changed();
            ui.end_row();
        });

    ui.add_space(6.0);
    ui.label("正文对齐");
    ui.horizontal(|ui| {
        changed |= ui
            .selectable_value(&mut prefs.text_alignment, TextAlignment::Left, "左对齐")
            .changed();
        changed |= ui
            .selectable_value(&mut prefs.text_alignment, TextAlignment::Justify, "两端对齐")
            .changed();
    });

    ui.add_space(6.0);
    ui.label("主题模式");
    egui::ComboBox::from_id_salt("theme_mode_combo")
        .selected_text(theme_label(prefs.theme_mode))
        .show_ui(ui, |ui| {
            changed |= ui
                .selectable_value(&mut prefs.theme_mode, ThemeMode::System, "跟随系统")
                .changed();
            changed |= ui
                .selectable_value(&mut prefs.theme_mode, ThemeMode::Light, "浅色")
                .changed();
            changed |= ui
                .selectable_value(&mut prefs.theme_mode, ThemeMode::Dark, "深色")
                .changed();
        });

    ui.add_space(6.0);
    ui.label("配色方案");
    egui::ComboBox::from_id_salt("palette_combo")
        .selected_text(prefs.palette_id.label())
        .show_ui(ui, |ui| {
            for p in ReaderPaletteId::presets() {
                changed |= ui.selectable_value(&mut prefs.palette_id, p, p.label()).changed();
            }
            changed |= ui
                .selectable_value(&mut prefs.palette_id, ReaderPaletteId::Custom, "自定义")
                .changed();
        });

    if prefs.palette_id == ReaderPaletteId::Custom {
        ui.add_space(4.0);
        changed |= color_opt_row(ui, "浅色正文色", &mut prefs.light_text_color, 0xff1c1b1f);
        changed |= color_opt_row(ui, "浅色背景色", &mut prefs.light_bg_color, 0xfffffdf8);
        changed |= color_opt_row(ui, "深色正文色", &mut prefs.dark_text_color, 0xfff4f1ea);
        changed |= color_opt_row(ui, "深色背景色", &mut prefs.dark_bg_color, 0xff242424);
    }

    ui.add_space(10.0);
    if ui.button("恢复默认设置").clicked() {
        *prefs = ReaderPreferences::default();
        changed = true;
    }

    changed
}

fn theme_label(t: ThemeMode) -> &'static str {
    match t {
        ThemeMode::System => "跟随系统",
        ThemeMode::Light => "浅色",
        ThemeMode::Dark => "深色",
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
