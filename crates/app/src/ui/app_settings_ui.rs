//! 应用级设置页：「设置」页里的应用主题、Windows 按键绑定（点击录制改绑）、
//! AutoRead 速度。均持久化到 `app_settings` KV，改动即时生效。
//!
//! 视觉对齐 Flutter `reader_input_settings_page.dart`：Section 小标题（primary 色）、
//! Card 包裹的列表项、SegmentedButton（选中填充 primary）、Slider 行。

use egui::{Context, RichText, Ui};
use crate::performance::PerformancePreferences;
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
            .size(tokens::FONT_SETTINGS_TITLE)
            .strong()
            .color(p.on_surface),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new("控制整个应用（书架 / 设置 / 阅读界面）的浅色或深色外观。")
            .size(tokens::FONT_SETTINGS_BODY)
            .color(p.on_surface_variant),
    );
    ui.add_space(16.0);

    widgets::card(ui, &p, |ui| {
        ui.add_space(6.0);
        ui.label(
            RichText::new("外观模式")
                .size(15.0)
                .strong()
                .color(p.on_surface),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new("只影响首页、书架和设置页面；阅读正文主题仍在 Reader 的 Aa 面板中独立设置。")
                .size(tokens::FONT_SETTINGS_BODY)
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
/// `recording` 为 `(命令, 是否追加)`；追加保留旧键，非追加则替换整组绑定。
pub fn keybinding_page(
    ui: &mut Ui,
    ctx: &Context,
    bindings: &mut InputBindings,
    recording: &mut Option<(ReaderCommand, bool)>,
) -> bool {
    let p = theme::current_palette(ui.ctx());
    let mut changed = false;
    ui.add_space(4.0);
    ui.label(
        RichText::new("按键绑定（Windows）")
            .size(tokens::FONT_SETTINGS_TITLE)
            .strong()
            .color(p.on_surface),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new("每个动作可绑定多个键。「添加」追加按键，「改绑」替换整组；Esc 取消。")
            .size(tokens::FONT_SETTINGS_BODY)
            .color(p.on_surface_variant),
    );
    ui.add_space(12.0);

    // 先处理录制中的按键输入（行为与旧实现一致）。
    if let Some((cmd, append)) = *recording {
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
            if append {
                bindings.add(cmd, name);
            } else {
                bindings.set(cmd, name);
            }
            *recording = None;
            changed = true;
        } else if cancel {
            *recording = None;
        }
    }

    widgets::card(ui, &p, |ui| {
        ui.add_space(4.0);
        for cmd in ReaderCommand::ALL {
            let is_rec = recording.map(|(c, _)| c) == Some(cmd);
            let append_rec = recording.map(|(_, append)| append).unwrap_or(false);
            let add_label = if is_rec && append_rec { "按下按键…" } else { "添加" };
            let replace_label = if is_rec && !append_rec { "按下按键…" } else { "改绑" };
            let raw = bindings.binding(cmd);
            let key_text = if raw.is_empty() { "[ 未绑定 ]".to_string() } else { format!("[ {raw} ]") };
            if ui.available_width() < 460.0 {
                // 窄窗：命令名 + 当前按键同一行，录制 / 清除按钮换到下一行。
                // 不再用固定的 140 + 110 + 两个按钮宽度把卡片撑出屏幕。
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(cmd.label())
                                .size(tokens::FONT_SETTINGS_BODY)
                                .color(p.on_surface),
                        )
                        .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(&key_text)
                                .size(tokens::FONT_SETTINGS_SMALL)
                                .color(p.on_surface_variant),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if widgets::outlined_button(ui, &p, add_label).clicked() {
                        *recording = Some((cmd, true));
                    }
                    ui.add_space(4.0);
                    if widgets::outlined_button(ui, &p, replace_label).clicked() {
                        *recording = Some((cmd, false));
                    }
                    ui.add_space(4.0);
                    if widgets::outlined_button(ui, &p, "清除").clicked() {
                        bindings.set(cmd, "");
                        changed = true;
                    }
                });
                ui.add_space(10.0);
            } else {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        egui::vec2(140.0, 24.0),
                        egui::Label::new(
                            RichText::new(cmd.label())
                                .size(tokens::FONT_SETTINGS_BODY)
                                .color(p.on_surface),
                        ),
                    );
                    ui.add_sized(
                        egui::vec2(110.0, 24.0),
                        egui::Label::new(
                            RichText::new(&key_text)
                                .size(tokens::FONT_SETTINGS_SMALL)
                                .color(p.on_surface_variant),
                        ),
                    );
                    if widgets::outlined_button(ui, &p, add_label).clicked() {
                        *recording = Some((cmd, true));
                    }
                    if widgets::outlined_button(ui, &p, replace_label).clicked() {
                        *recording = Some((cmd, false));
                    }
                    if widgets::outlined_button(ui, &p, "清除").clicked() {
                        bindings.set(cmd, "");
                        changed = true;
                    }
                });
                ui.add_space(2.0);
            }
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
            .size(tokens::FONT_SETTINGS_TITLE)
            .strong()
            .color(p.on_surface),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new("滚动速度按像素/秒向下滚动；翻页间隔按秒自动翻到下一页。阅读时可在底栏「自动」里直接切换方式和调节。")
            .size(tokens::FONT_SETTINGS_BODY)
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
            "view_stream",
            "滚动速度",
            &mut speed,
            AutoReadPreferences::SPEED_MIN as f32..=AutoReadPreferences::SPEED_MAX as f32,
            1.0,
            " px/s",
        ) {
            prefs.vertical_speed = speed.round() as u32;
            changed = true;
        }
        ui.add_space(4.0);
        if widgets::slider_row(
            ui,
            &p,
            "history",
            "翻页间隔",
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

/// 「窗口与托盘」页：两个入口开关，状态栏显示 / 托盘栏显示，至少保留一个。
///
/// 注：用户口语里的「状态栏」即 Windows 任务栏（taskbar），「托盘栏」即系统托盘区。
/// 字段与 xaocen `WindowsShellPreferences.showTaskbarIcon / showTrayIcon` 对应。
pub fn window_shell_page(
    ui: &mut Ui,
    prefs: &mut crate::shell::WindowShellPrefs,
    performance: &mut PerformancePreferences,
    toast: &mut Option<String>,
) -> (bool, bool) {
    let p = theme::current_palette(ui.ctx());
    let mut changed = false;
    let mut performance_changed = false;
    ui.add_space(4.0);
    ui.label(
        RichText::new("窗口与托盘")
            .size(tokens::FONT_SETTINGS_TITLE)
            .strong()
            .color(p.on_surface),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new("选择应用出现在哪里。两个入口至少要保留一个，避免窗口藏在后台后找不回来。")
            .size(tokens::FONT_SETTINGS_BODY)
            .color(p.on_surface_variant),
    );
    ui.add_space(16.0);

    widgets::card(ui, &p, |ui| {
        ui.add_space(6.0);
        // 在状态栏（任务栏）显示。
        let mut taskbar = prefs.show_taskbar;
        if widgets::toggle_row(
            ui,
            &p,
            "▣",
            "在状态栏显示",
            "在 Windows 任务栏显示应用按钮",
            &mut taskbar,
        ) {
            if !taskbar && !prefs.show_tray {
                *toast = Some("状态栏和托盘栏至少保留一个入口".to_string());
            } else if taskbar != prefs.show_taskbar {
                prefs.show_taskbar = taskbar;
                changed = true;
            }
        }
        ui.add_space(2.0);
        // 在托盘栏（系统托盘）显示。
        let mut tray = prefs.show_tray;
        if widgets::toggle_row(
            ui,
            &p,
            "◉",
            "在托盘栏显示",
            "在系统托盘区显示图标（Win10 可能收在 ^ 里，可拖到任务栏；左键恢复，右键菜单）",
            &mut tray,
        ) {
            if !tray && !prefs.show_taskbar {
                *toast = Some("状态栏和托盘栏至少保留一个入口".to_string());
            } else if tray != prefs.show_tray {
                prefs.show_tray = tray;
                changed = true;
                if tray {
                    *toast = Some(
                        "托盘图标已开启：Win10 可能把它收在右下角 ^ 里，点开「^」并拖到任务栏即可固定"
                            .to_string(),
                    );
                }
            }
        }
        ui.add_space(6.0);
    });

    ui.add_space(12.0);
    ui.label(
        RichText::new(format!(
            "状态栏：{}    托盘栏：{}",
            if prefs.show_taskbar { "显示" } else { "隐藏" },
            if prefs.show_tray { "显示" } else { "隐藏" }
        ))
        .size(tokens::FONT_SETTINGS_SMALL)
        .color(p.on_surface_variant),
    );

    ui.add_space(16.0);
    widgets::section_label(ui, &p, "性能优先");
    widgets::card(ui, &p, |ui| {
        ui.add_space(6.0);
        if widgets::toggle_row(
            ui,
            &p,
            "▲",
            "优先使用电脑性能",
            "Windows 进程优先级设为“高于正常”，让阅读器优先获得 CPU；默认开启",
            &mut performance.priority_boost,
        ) {
            performance_changed = true;
        }
        ui.add_space(2.0);
        if widgets::toggle_row(
            ui,
            &p,
            "▣",
            "显卡加速（重启生效）",
            "开启后下一次启动使用硬件 OpenGL；若显卡不兼容，关闭此项恢复软件渲染",
            &mut performance.hardware_gl,
        ) {
            performance_changed = true;
            *toast = Some("显卡加速设置已保存，重启阅读器后生效".to_string());
        }
        ui.add_space(6.0);
    });
    ui.add_space(8.0);
    ui.label(
        RichText::new(format!(
            "进程优先级：{}    显卡加速：{}",
            if performance.priority_boost { "高于正常" } else { "正常" },
            if performance.hardware_gl { "下次启动开启" } else { "关闭" }
        ))
        .size(tokens::FONT_SETTINGS_SMALL)
        .color(p.on_surface_variant),
    );
    (changed, performance_changed)
}
