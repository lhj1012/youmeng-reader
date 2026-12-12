//! 阅读页：真实字体行粒度分页、←/→ 翻页、Aa 设置、目录 / 书签 / 搜索面板，
//! 以及进度持久化（UTF-16 偏移写回 `reading_progress`）。

use egui::{Context, Key};
use xaocen_core::search_text;
use xaocen_core::settings::ReaderPreferences;
use xaocen_core::store::Store;

use super::ReaderSession;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReaderAction {
    None,
    Back,
}

/// 保存当前进度到 `reading_progress`。
fn persist(store: &Store, sess: &ReaderSession) {
    let _ = store.update_progress(sess.book_id, sess.current_locator(), sess.progress_percent());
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
            if ui.selectable_label(sess.show_toc, "目录").clicked() {
                sess.show_toc = !sess.show_toc;
            }
            if ui.selectable_label(sess.show_bookmarks, "书签").clicked() {
                sess.show_bookmarks = !sess.show_bookmarks;
                if sess.show_bookmarks {
                    // 打开面板时刷新一次列表（在下方侧栏读取）。
                }
            }
            if ui.selectable_label(sess.show_search, "搜索").clicked() {
                sess.show_search = !sess.show_search;
            }
            if ui.button("Aa 设置").clicked() {
                sess.show_settings = !sess.show_settings;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!(
                    "第 {}/{} 页 · {:.1}%",
                    sess.page_index + 1,
                    sess.page_count().max(1),
                    sess.progress_percent()
                ));
            });
        });
    });

    // 右侧设置面板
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

    // 左侧导航面板：目录 / 书签 / 搜索（可同时显示，顺序排列）。
    if sess.show_toc || sess.show_bookmarks || sess.show_search {
        egui::SidePanel::left("reader_nav_panel")
            .resizable(true)
            .default_width(300.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if sess.show_toc {
                        toc_section(ui, store, sess);
                        ui.separator();
                    }
                    if sess.show_bookmarks {
                        bookmarks_section(ui, store, sess, toast);
                        ui.separator();
                    }
                    if sess.show_search {
                        search_section(ui, store, sess);
                    }
                });
            });
    }

    egui::CentralPanel::default().show(ctx, |ui| {
        let avail = ui.available_size();
        // 预留底部翻页条高度。
        let text_h = (avail.y - 44.0).max(120.0);
        sess.ensure_measured(ctx, prefs, avail.x, text_h);

        // 键盘 ←/→ 翻页。
        let mut dir = 0i32;
        ui.input(|i| {
            if i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::Space) {
                dir = 1;
            } else if i.key_pressed(Key::ArrowLeft) {
                dir = -1;
            }
        });
        if dir == 1 {
            sess.next_page();
            persist(store, sess);
        } else if dir == -1 {
            sess.prev_page();
            persist(store, sess);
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
                rt = rt.strong();
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.add(egui::Label::new(rt));
            });
        });

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("◀ 上一页").clicked() {
                sess.prev_page();
                persist(store, sess);
            }
            if ui.button("下一页 ▶").clicked() {
                sess.next_page();
                persist(store, sess);
            }
            ui.separator();
            ui.label(format!(
                "第 {}/{} 页 · {:.1}%",
                sess.page_index + 1,
                sess.page_count().max(1),
                sess.progress_percent()
            ));
            if let Some(t) = toast.as_ref() {
                ui.separator();
                ui.label(t);
            }
        });
    });

    action
}

fn toc_section(ui: &mut egui::Ui, store: &Store, sess: &mut ReaderSession) {
    ui.heading("目录");
    if sess.toc.is_empty() {
        ui.label("未识别到章节，仍可按页翻阅。");
        return;
    }
    ui.label(format!("共 {} 章", sess.toc.len()));
    let mut jump: Option<usize> = None;
    for e in &sess.toc {
        ui.horizontal(|ui| {
            ui.add_space(e.level as f32 * 12.0);
            let label = if e.level == 0 {
                egui::RichText::new(&e.title).strong()
            } else {
                egui::RichText::new(&e.title)
            };
            if ui.add(egui::Button::new(label).frame(false)).clicked() {
                jump = Some(e.start_char_offset);
            }
        });
    }
    if let Some(loc) = jump {
        sess.goto_locator(loc);
        persist(store, sess);
    }
}

fn bookmarks_section(
    ui: &mut egui::Ui,
    store: &Store,
    sess: &mut ReaderSession,
    toast: &mut Option<String>,
) {
    ui.heading("书签");
    if ui.button("＋ 在当前位置添加书签").clicked() {
        match store.insert_bookmark(sess.book_id, sess.current_locator(), None) {
            Ok(_) => *toast = Some("已添加书签".to_string()),
            Err(e) => *toast = Some(format!("添加书签失败: {e}")),
        }
    }
    let marks = store.list_bookmarks(sess.book_id).unwrap_or_default();
    if marks.is_empty() {
        ui.label("暂无书签。");
        return;
    }
    let total = sess.total_units().max(1);
    let mut jump: Option<usize> = None;
    let mut del: Option<i64> = None;
    for (id, loc, note) in &marks {
        ui.horizontal(|ui| {
            let pct = (*loc as f64 / total as f64 * 100.0).clamp(0.0, 100.0);
            let label = match note {
                Some(n) if !n.is_empty() => format!("{n}  @{loc} ({pct:.0}%)"),
                _ => format!("@{loc} ({pct:.0}%)"),
            };
            if ui.add(egui::Button::new(label).frame(false)).clicked() {
                jump = Some(*loc);
            }
            if ui.small_button("删除").clicked() {
                del = Some(*id);
            }
        });
    }
    if let Some(id) = del {
        let _ = store.delete_bookmark(id);
    }
    if let Some(loc) = jump {
        sess.goto_locator(loc);
        persist(store, sess);
    }
}

fn search_section(ui: &mut egui::Ui, store: &Store, sess: &mut ReaderSession) {
    ui.heading("搜索");
    let mut do_search = false;
    ui.horizontal(|ui| {
        let resp = ui.text_edit_singleline(&mut sess.search_query);
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            do_search = true;
        }
        if ui.button("搜索").clicked() {
            do_search = true;
        }
    });
    if do_search {
        sess.search_hits = search_text(&sess.text, &sess.search_query, 300);
    }
    ui.label(format!("命中 {} 处", sess.search_hits.len()));
    let mut jump: Option<usize> = None;
    for h in &sess.search_hits {
        if ui
            .add(egui::Button::new(&h.snippet).frame(false))
            .clicked()
        {
            jump = Some(h.start_char_offset);
        }
    }
    if let Some(loc) = jump {
        sess.goto_locator(loc);
        persist(store, sess);
    }
}

// 说明：`estimate_chars_per_page` 已不再作为主路径；分页改为真实字体测量。
// 保留一个简单估算以便非 GUI 场景/调试对照。
#[allow(dead_code)]
pub fn estimate_chars_per_page(prefs: &ReaderPreferences, width: f32, height: f32) -> usize {
    let usable_w = (width - prefs.padding_left - prefs.padding_right).max(40.0);
    let usable_h = (height - prefs.padding_top - prefs.padding_bottom).max(40.0);
    let fs = prefs.font_size.max(6.0);
    let char_w = (fs * 0.55).max(1.0);
    let line_h = (fs * prefs.line_height).max(1.0);
    let cols = (usable_w / char_w).floor().max(1.0);
    let rows = (usable_h / line_h).floor().max(1.0);
    ((cols * rows).floor() as usize).max(1)
}
