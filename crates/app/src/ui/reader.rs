//! 阅读页：按字号/边距估算每页容量分页、←/→ 翻页、Aa 设置面板实时重排。

use egui::{Context, Key};
use xaocen_core::settings::ReaderPreferences;
use xaocen_core::store::Store;

use super::ReaderSession;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReaderAction {
    None,
    Back,
}

/// 基于字号、行距、段距、边距的**字符数估算**，得到每页 UTF-16 码元容量。
pub fn estimate_chars_per_page(prefs: &ReaderPreferences, width: f32, height: f32) -> usize {
    let usable_w = (width - prefs.padding_left - prefs.padding_right).max(40.0);
    let usable_h = (height - prefs.padding_top - prefs.padding_bottom).max(40.0);
    let fs = prefs.font_size.max(6.0);
    let char_w = (fs * 0.55).max(1.0);
    let line_h = (fs * prefs.line_height).max(1.0);
    let cols = (usable_w / char_w).floor().max(1.0);
    let rows = (usable_h / line_h).floor().max(1.0);
    // 段距相当于占掉若干行。
    let para_lines = prefs.paragraph_spacing / line_h;
    let eff_rows = (rows - para_lines).max(1.0);
    ((cols * eff_rows).floor() as usize).max(1)
}

pub fn show(
    ctx: &Context,
    store: &Store,
    prefs: &mut ReaderPreferences,
    sess: &mut ReaderSession,
    toast: &mut Option<String>,
) -> ReaderAction {
    let mut action = ReaderAction::None;

    egui::TopBottomPanel::top("reader_toolbar").show(ctx, |ui| {
        ui.horizontal(|ui| {
            if ui.button("← 返回书架").clicked() {
                action = ReaderAction::Back;
            }
            ui.separator();
            ui.label(egui::RichText::new(format!("《{}》", sess.title)).strong());
            ui.separator();
            if ui.button("Aa 设置").clicked() {
                sess.show_settings = !sess.show_settings;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!(
                    "第 {}/{} 页",
                    sess.page_index + 1,
                    sess.page_count().max(1)
                ));
            });
        });
    });

    if sess.show_settings {
        egui::SidePanel::right("reader_settings_panel")
            .resizable(true)
            .default_width(320.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    super::settings_panel::show(ui, prefs);
                });
            });
    }

    egui::CentralPanel::default().show(ctx, |ui| {
        let avail = ui.available_size();
        sess.ensure_layout(prefs, avail.x, avail.y);

        // 键盘 ←/→ 翻页。
        let mut dir = 0i32;
        ui.input(|i| {
            if i.key_pressed(Key::ArrowRight) {
                dir = 1;
            } else if i.key_pressed(Key::ArrowLeft) {
                dir = -1;
            }
        });
        if dir == 1 {
            sess.next_page();
            let _ = store.update_progress(sess.book_id, sess.current_locator(), sess.progress_percent());
        } else if dir == -1 {
            sess.prev_page();
            let _ = store.update_progress(sess.book_id, sess.current_locator(), sess.progress_percent());
        }

        let (fg, bg) = super::theme::resolve_theme(prefs);
        let pad_x = prefs.padding_left.max(0.0);
        let pad_y = prefs.padding_top.max(0.0);
        let frame = egui::Frame::none()
            .fill(bg)
            .inner_margin(egui::Margin::symmetric(pad_x, pad_y));

        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let body = sess.current_page_text();
            let mut rt = egui::RichText::new(body).color(fg).size(prefs.font_size);
            if prefs.text_alignment == xaocen_core::settings::TextAlignment::Justify {
                // egui 无原生 two-sided justify，这里以占满宽度近似。
                rt = rt.strong();
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.add(egui::Label::new(rt));
            });
        });

        // 底部翻页按钮 + 页码。
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("◀ 上一页").clicked() {
                sess.prev_page();
                let _ = store.update_progress(sess.book_id, sess.current_locator(), sess.progress_percent());
            }
            if ui.button("下一页 ▶").clicked() {
                sess.next_page();
                let _ = store.update_progress(sess.book_id, sess.current_locator(), sess.progress_percent());
            }
            ui.separator();
            ui.label(format!(
                "第 {}/{} 页",
                sess.page_index + 1,
                sess.page_count().max(1)
            ));
            if let Some(t) = toast.as_ref() {
                ui.separator();
                ui.label(t);
            }
        });
    });

    action
}
