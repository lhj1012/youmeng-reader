//! 应用级设置页：「设置」页里的应用主题、Windows 按键绑定（点击录制改绑）、
//! AutoRead 速度。均持久化到 `app_settings` KV，改动即时生效。

use egui::{Context, Ui};
use youmeng_core::prefs_ext::{AutoReadPreferences, InputBindings, ReaderCommand};
use youmeng_core::settings::ThemeMode;

/// 「应用主题」页：system / light / dark。返回是否更改。
pub fn app_theme_page(ui: &mut Ui, mode: &mut ThemeMode) -> bool {
    let mut changed = false;
    ui.heading("应用主题");
    ui.label("控制整个应用（书架 / 设置 / 阅读界面）的浅色或深色外观。");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        changed |= ui
            .selectable_value(mode, ThemeMode::System, "跟随系统")
            .changed();
        changed |= ui
            .selectable_value(mode, ThemeMode::Light, "浅色")
            .changed();
        changed |= ui
            .selectable_value(mode, ThemeMode::Dark, "深色")
            .changed();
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
    let mut changed = false;
    ui.heading("按键绑定（Windows）");
    ui.label("点击「录制」后按下目标键完成改绑；Esc 取消。仅 Windows 桌面端生效。");
    ui.add_space(4.0);

    // 先处理录制中的按键输入。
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

    egui::Grid::new("keybindings_grid")
        .num_columns(3)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label(egui::RichText::new("命令").strong());
            ui.label(egui::RichText::new("当前按键").strong());
            ui.label(egui::RichText::new("操作").strong());
            ui.end_row();

            for cmd in ReaderCommand::ALL {
                ui.label(cmd.label());
                ui.label(bindings.binding(cmd));
                ui.horizontal(|ui| {
                    let is_rec = *recording == Some(cmd);
                    let label = if is_rec { "按下按键…" } else { "录制" };
                    if ui.button(label).clicked() {
                        *recording = Some(cmd);
                    }
                    if ui.small_button("清除").clicked() {
                        bindings.set(cmd, "");
                        changed = true;
                    }
                });
                ui.end_row();
            }
        });

    ui.add_space(8.0);
    if ui.button("恢复默认按键").clicked() {
        bindings.restore_defaults();
        *recording = None;
        changed = true;
    }
    changed
}

/// 「AutoRead」页：纵向速度 2–100、分页间隔 5–120 秒。返回是否更改。
pub fn autoread_page(ui: &mut Ui, prefs: &mut AutoReadPreferences) -> bool {
    let mut changed = false;
    ui.heading("自动阅读");
    ui.label("控制自动阅读的滚动速度与分页模式下的翻页间隔。");
    ui.add_space(4.0);
    let mut speed = prefs.vertical_speed as i32;
    let mut interval = prefs.page_interval_seconds as i32;
    ui.horizontal(|ui| {
        ui.label("纵向速度");
        if ui
            .add(
                egui::Slider::new(
                    &mut speed,
                    AutoReadPreferences::SPEED_MIN as i32..=AutoReadPreferences::SPEED_MAX as i32,
                )
                .text(""),
            )
            .changed()
        {
            prefs.vertical_speed = speed as u32;
            changed = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label("分页间隔");
        if ui
            .add(
                egui::Slider::new(
                    &mut interval,
                    AutoReadPreferences::INTERVAL_MIN as i32
                        ..=AutoReadPreferences::INTERVAL_MAX as i32,
                )
                .suffix(" 秒"),
            )
            .changed()
        {
            prefs.page_interval_seconds = interval as u32;
            changed = true;
        }
    });
    if ui.button("恢复 AutoRead 默认").clicked() {
        *prefs = AutoReadPreferences::default();
        changed = true;
    }
    changed
}
