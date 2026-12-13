//! 应用级设置页：「设置」页里的应用主题、Windows 按键绑定（点击录制改绑）、
//! AutoRead 速度。均持久化到 `app_settings` KV，改动即时生效。
//!
//! 视觉对齐 Flutter `reader_input_settings_page.dart`：Section 小标题（primary 色）、
//! Card 包裹的列表项、SegmentedButton（选中填充 primary）、Slider 行。

use egui::{Context, RichText, Ui};
use youmeng_core::prefs_ext::{AutoReadPreferences, InputBindings, ReaderCommand};
use youmeng_core::settings::ThemeMode;

use super::theme::{self, tokens};
use super::widgets;

const THEME_OPTIONS: [&str; 3] = ["跟随系统", "浅色", "深色"];

fn theme_index(m: ThemeMode) -> usize {
    match m {
        ThemeMode::System => 0,
        ThemeMode::Light => 1,
        ThemeMode::Dark => 2,
    }
}

fn theme_from_index(i: usize) -> ThemeMode {
    match i {
        1 => ThemeMode::Light,
        2 => ThemeMode::Dark,
        _ => ThemeMode::System,
    }
}

/// 「应用主题」页：system / light / dark。返回是否更改。
pub fn app_theme_page(ui: &mut Ui, mode: &mut ThemeMode) -> bool {
    let p = theme::current_palette(ui.ctx());
    let mut changed = false;
    ui.add_space(4.0);
    ui.label(
        RichText::new("应用主题")
            .size(tokens::FONT_HEADLINE_SMALL)
            .strong()
            .color(p.on_surface),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new("控制整个应用（书架 / 设置 / 阅读界面）的浅色或深色外观。")
            .size(tokens::FONT_BODY_MEDIUM)
            .color(p.on_surface_variant),
    );
    ui.add_space(16.0);

    widgets::card(ui, &p, |ui| {
        ui.add_space(6.0);
        ui.label(
            RichText::new("外观模式")
                .size(tokens::FONT_TITLE_MEDIUM)
                .strong()
                .color(p.on_surface),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new("只影响首页、书架和设置页面；阅读正文主题仍在 Reader 的 Aa 面板中独立设置。")
                .size(tokens::FONT_BODY_MEDIUM)
                .color(p.on_surface_variant),
        );
        ui.add_space(12.0);
        let mut idx = theme_index(*mode);
        if widgets::segmented(ui, &p, &THEME_OPTIONS, &mut idx) {
            *mode = theme_from_index(idx);
            changed = true;
        }
        ui.add_space(6.0);
    });
    changed
}

/// 「按键绑定」页：列出 7 个 ReaderCommand，展示当前键、点击「录制」后按键改绑、恢复默认。
///
/// `recording` 为正在录制的命令（None 表示未录制）。返回是否发生了绑定更改。
pub fn keybinding_page(
    ui: &mut Ui,
    ctx: &Context,
    bindings: &mut InputBindings,
    recording: &mut Option<ReaderCommand>,
) -> bool {
    let p = theme::current_palette(ui.ctx());
    let mut changed = false;
    ui.add_space(4.0);
    ui.label(
        RichText::new("按键绑定（Windows）")
            .size(tokens::FONT_HEADLINE_SMALL)
            .strong()
            .color(p.on_surface),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new("点击「录制」后按下目标键完成改绑；Esc 取消。仅 Windows 桌面端生效。")
            .size(tokens::FONT_BODY_MEDIUM)
            .color(p.on_surface_variant),
    );
    ui.add_space(12.0);

    // 先处理录制中的按键输入（行为与旧实现一致）。
    if let Some(cmd) = *recording {
        let mut captured: Option<String> = None;
        let mut cancel = false;
        ctx.input(|i| {
            for ev in &i.events {
                if let egui::Event::Key {
                    key,
                    pressed,
                    repeat,
                    ..
                } = ev
                {
                    if *pressed && !*repeat {
                        if *key == egui::Key::Escape {
                            cancel = true;
                        } else {
                            captured = Some(key.name().to_string());
                        }
                    }
                }
            }
        });
        if let Some(name) = captured {
            bindings.set(cmd, name);
            *recording = None;
            changed = true;
        } else if cancel {
            *recording = None;
        }
    }

    widgets::card(ui, &p, |ui| {
        ui.add_space(4.0);
        for cmd in ReaderCommand::ALL {
            ui.horizontal(|ui| {
                ui.add_sized(
                    egui::vec2(140.0, 24.0),
                    egui::Label::new(
                        RichText::new(cmd.label())
                            .size(tokens::FONT_BODY_MEDIUM)
                            .color(p.on_surface),
                    ),
                );
                ui.add_sized(
                    egui::vec2(110.0, 24.0),
                    egui::Label::new(
                        RichText::new(format!("[ {} ]", bindings.binding(cmd)))
                            .size(tokens::FONT_BODY_SMALL)
                            .color(p.on_surface_variant),
                    ),
                );
                let is_rec = *recording == Some(cmd);
                let rec_label = if is_rec { "按下按键…" } else { "录制" };
                if widgets::outlined_button(ui, &p, rec_label).clicked() {
                    *recording = Some(cmd);
                }
                if widgets::outlined_button(ui, &p, "清除").clicked() {
                    bindings.set(cmd, "");
                    changed = true;
                }
            });
            ui.add_space(2.0);
        }
        ui.add_space(4.0);
    });

    ui.add_space(12.0);
    if widgets::filled_button(ui, &p, "恢复默认按键").clicked() {
        bindings.restore_defaults();
        *recording = None;
        changed = true;
    }
    changed
}

/// 「AutoRead」页：纵向速度 2–100、分页间隔 5–120 秒。返回是否更改。
pub fn autoread_page(ui: &mut Ui, prefs: &mut AutoReadPreferences) -> bool {
    let p = theme::current_palette(ui.ctx());
    let mut changed = false;
    ui.add_space(4.0);
    ui.label(
        RichText::new("自动阅读")
            .size(tokens::FONT_HEADLINE_SMALL)
            .strong()
            .color(p.on_surface),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new("控制自动阅读的滚动速度与分页模式下的翻页间隔。")
            .size(tokens::FONT_BODY_MEDIUM)
            .color(p.on_surface_variant),
    );
    ui.add_space(16.0);

    let mut speed = prefs.vertical_speed as f32;
    let mut interval = prefs.page_interval_seconds as f32;
    widgets::card(ui, &p, |ui| {
        ui.add_space(8.0);
        if widgets::slider_row(
            ui,
            &p,
            "⏩",
            "纵向速度",
            &mut speed,
            AutoReadPreferences::SPEED_MIN as f32..=AutoReadPreferences::SPEED_MAX as f32,
            1.0,
            "",
        ) {
            prefs.vertical_speed = speed.round() as u32;
            changed = true;
        }
        ui.add_space(4.0);
        if widgets::slider_row(
            ui,
            &p,
            "⏱",
            "分页间隔",
            &mut interval,
            AutoReadPreferences::INTERVAL_MIN as f32..=AutoReadPreferences::INTERVAL_MAX as f32,
            1.0,
            " 秒",
        ) {
            prefs.page_interval_seconds = interval.round() as u32;
            changed = true;
        }
        ui.add_space(8.0);
    });

    ui.add_space(12.0);
    if widgets::filled_button(ui, &p, "恢复 AutoRead 默认").clicked() {
        *prefs = AutoReadPreferences::default();
        changed = true;
    }
    changed
}
