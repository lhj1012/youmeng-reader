//! 阅读页：真实字体行粒度分页 / 滚动两种模式、←/→ 与可绑定按键翻页、Aa 设置面板
//! （4 分类）、目录/书签/搜索、顶/底信息栏（按 45 设置项渲染）、自动阅读，
//! 以及进度持久化（UTF-16 偏移写回 `reading_progress`）。

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::{Context, Key};
use youmeng_core::prefs_ext::{AutoReadPreferences, InputBindings, ReaderCommand, ReaderViewMode};
use youmeng_core::search_text;
use youmeng_core::settings::{InfoSlot, ReaderPreferences, TimeDisplayMode};
use youmeng_core::store::Store;

use super::autorea::AutoRead;
use super::theme::{self, tokens};
use super::{widgets, ReaderSession};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderAction {
    None,
    Back,
    ViewModeChanged,
    ImportFont,
}

/// 保存当前进度到 `reading_progress`。
fn persist(store: &Store, sess: &ReaderSession) {
    let _ = store.update_progress(sess.book_id, sess.current_locator(), sess.progress_percent());
}

/// 底部 chrome 单项的绘制：给定精确矩形，用 painter 画 hover 底、图标与文字。
/// 交互由调用方在**同一矩形**上 `ui.interact`（Foreground Area 内，不嵌套 child_ui，
/// 不会出现点击落空）。
fn paint_bottom_chrome_item(
    ui: &egui::Ui,
    p: &theme::Palette,
    rect: egui::Rect,
    icon: &str,
    label: &str,
    selected: bool,
    hovered: bool,
) {
    let fg = if selected {
        p.primary
    } else {
        p.on_surface_variant
    };
    if hovered {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(12.0),
            p.primary.gamma_multiply(0.08),
        );
    }
    // 对齐 xaocen `_ChromeAction`: SizedBox(height:62) 中轴居中排 Icon(size:21) + 3 + labelSmall。
    let icon_center = egui::pos2(rect.center().x, rect.top() + 22.5);
    if widgets::is_vector_icon(icon) {
        widgets::paint_icon(
            ui.painter(),
            icon,
            icon_center,
            tokens::READER_BOTTOM_ICON,
            fg,
        );
    } else {
        ui.painter().text(
            icon_center,
            egui::Align2::CENTER_CENTER,
            icon,
            egui::FontId::proportional(tokens::READER_BOTTOM_ICON),
            fg,
        );
    }
    ui.painter().text(
        egui::pos2(rect.center().x, rect.top() + 43.5),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(tokens::FONT_LABEL_SMALL),
        fg,
    );
}

/// 自动阅读进行中 chrome 的自动隐藏时长（对齐 xaocen `readerAutomationHideAfter = 2500ms`）。
pub const AUTO_HIDE_AFTER: Duration = Duration::from_millis(2500);

/// chrome 是否应因超时自动隐藏：**仅自动阅读推进中**才计时；正常阅读永不自动隐藏。
pub fn should_auto_hide(auto_running: bool, show_controls: bool, elapsed: Duration) -> bool {
    auto_running && show_controls && elapsed >= AUTO_HIDE_AFTER
}

/// 「第 N 章 标题」（无目录时回退页码）。
fn chapter_line_at(sess: &ReaderSession, loc: usize) -> String {
    if sess.toc.is_empty() {
        // 对齐 xaocen ReaderProgressLabels.wholeDocument。
        return "全文".to_string();
    }
    // toc 按 start_char_offset 升序：二分定位 locator 所在章（1654 章也不必每帧线性扫）。
    let pp = sess.toc.partition_point(|e| e.start_char_offset <= loc);
    let idx = if pp == 0 { 0 } else { pp - 1 };
    // EPUB 目录首项常是整本书名（level 0），随后才是「第1章」的 level 1 条目。
    // 章号按正文条目计数：书名占位不算一章，否则刚跳到第1章会被标成「第2章」。
    let first_content = sess.toc.iter().position(|e| e.level > 0).unwrap_or(0);
    let chapter_no = if idx < first_content {
        1
    } else {
        idx - first_content + 1
    };
    format!("第 {} 章 {}", chapter_no, sess.toc[idx].title)
}

fn chapter_line(sess: &ReaderSession) -> String {
    chapter_line_at(sess, sess.current_locator())
}

/// 顶栏第二行：当前阅读方式（xaocen `'分页阅读' / '滚动阅读'`）。
fn read_mode_label(sess: &ReaderSession) -> &'static str {
    match sess.view_mode {
        ReaderViewMode::Paged => "分页阅读",
        ReaderViewMode::Scroll => "滚动阅读",
    }
}

/// 顶栏第四行左侧：xaocen 规则 —— 分页模式「本章 p / q 页」，滚动模式「本章 N%」。
fn top_chapter_progress_text(sess: &ReaderSession) -> String {
    if sess.toc.is_empty() {
        return String::new();
    }
    let loc = sess.current_locator();
    let pp = sess.toc.partition_point(|e| e.start_char_offset <= loc);
    let ci = if pp == 0 { 0 } else { pp - 1 };
    match sess.view_mode {
        ReaderViewMode::Scroll => chapter_progress_text(sess),
        ReaderViewMode::Paged => {
            if sess.pages.is_empty() {
                return "本章 0 / 0 页".to_string();
            }
            let cur_page = super::paging::page_index_for_locator(&sess.pages, loc);
            let start_loc = sess.toc[ci].start_char_offset;
            let start_page = super::paging::page_index_for_locator(&sess.pages, start_loc);
            let end_page = match sess.toc.get(ci + 1) {
                Some(next) => super::paging::page_index_for_locator(&sess.pages, next.start_char_offset),
                None => sess.pages.len(),
            };
            let total = end_page.saturating_sub(start_page).max(1);
            let current = cur_page.saturating_sub(start_page) + 1;
            format!("本章 {} / {} 页", current.min(total), total)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &Context,
    store: &Store,
    prefs: &mut ReaderPreferences,
    sess: &mut ReaderSession,
    toast: &mut Option<String>,
    fonts: &[String],
    auto_read_prefs: &mut AutoReadPreferences,
    auto_read: &mut AutoRead,
    bindings: &InputBindings,
) -> ReaderAction {
    let mut action = ReaderAction::None;
    let view_mode_before = sess.view_mode;
    let auto_was_running = auto_read.running();
    // 自动阅读只在前台运行：主窗口明确失去焦点时立即停止（而不是仅暂停）。
    // `None` 表示平台尚未上报焦点状态，不在此时误停。
    let window_focused = ctx.input(|i| i.viewport().focused);
    if auto_read.should_stop_on_focus(window_focused) {
        auto_read.stop();
        sess.last_interaction = Instant::now();
        *toast = Some("窗口已失去焦点，自动阅读已停止".to_string());
        ctx.request_repaint();
    }
    // 正文轻点（按下 → 未拖动抬起）：直接看原始指针事件 + 命中 egui 层。
    // 不能只靠底层 `ui.interact(body).clicked()`：ScrollArea 自己注册了 Sense::drag 的
    // 覆盖区域，真实窗口里点正文文字时按下会被它优先拿走，底层 body 永远收不到 clicked。
    // 只有命中 Background 层（中央正文）才切换 chrome；Foreground/Tooltip 层的
    // 顶底栏、自动阅读条、toast、弹层都不算正文点击。
    let body_tap_pos = ctx.input(|i| {
        if i.pointer.button_clicked(egui::PointerButton::Primary) {
            i.pointer.interact_pos()
        } else {
            None
        }
    });
    if body_tap_pos.is_some() {
        // 暂停指示条被用户唤醒后，重新计算 3 秒自动隐藏时间。
        auto_read.poke_overlay();
    }

    // 事件驱动重绘：指针移动 / 按键时请求重绘（软件渲染下 hover 不滞后）；
    // 不做无条件每帧重绘。
    let input_active = ctx.input(|i| {
        i.pointer.delta() != egui::Vec2::ZERO
            || i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key { pressed: true, .. } | egui::Event::PointerMoved { .. }
                )
            })
    });
    if input_active {
        ctx.request_repaint();
    }

    // PDF：Ctrl + 滚轮调整缩放倍率（影响渲染分辨率）。
    if sess.format.is_pdf() {
        let scroll = ctx.input(|i| i.raw_scroll_delta.y);
        if scroll.abs() > 0.01 && ctx.input(|i| i.modifiers.ctrl) {
            sess.pdf_zoom = (sess.pdf_zoom * (1.0 + scroll * 0.002)).clamp(0.5, 3.0);
        }
    }

    // 字体选择变化时应用（失败回退默认并提示）。
    if sess.applied_font != prefs.font_id {
        match theme::apply_reader_font(ctx, prefs.font_id.as_deref(), &default_fonts_root()) {
            Ok(status) => {
                if status != "default" && !status.starts_with("loaded") {
                    *toast = Some(format!("字体状态: {status}"));
                }
                sess.applied_font = prefs.font_id.clone();
            }
            Err(e) => {
                *toast = Some(format!("字体加载失败，回退默认：{e}"));
                prefs.font_id = None;
                sess.applied_font = None;
                theme::install_cjk_fonts(ctx);
            }
        }
    }

    let chrome_visible = sess.show_controls;
    let p = theme::current_palette(ctx);
    let screen = ctx.screen_rect();
    let is_desktop = screen.width() >= tokens::DESKTOP_BREAKPOINT;

    // ---- 浮动 chrome 几何 ----
    // 顶/底栏改用 Foreground 层的 Area 浮在正文之上（对齐 xaocen 的 Stack 叠放）：
    // 不参与布局 ⇒ 不挤压正文；隐藏时不创建 Area ⇒ 不残留任何占位/黑块。
    let top_bar_h = tokens::READER_TOP_CHROME_HEIGHT;
    let top_rect = egui::Rect::from_min_size(screen.min, egui::vec2(screen.width(), top_bar_h));
    let bottom_bar_h = tokens::READER_BOTTOM_ITEM_HEIGHT;
    // xaocen `_ChromeAction(expanded:false)` 每项固定宽 72；用户已删「更多」，故 4 项 = 288。
    let bottom_w = 288.0f32.min((screen.width() - 24.0).max(200.0));
    let bottom_rect = egui::Rect::from_min_size(
        egui::pos2(
            screen.center().x - bottom_w * 0.5,
            screen.bottom() - 10.0 - bottom_bar_h,
        ),
        egui::vec2(bottom_w, bottom_bar_h),
    );

    // ---- 顶栏（surface + 78 高；对齐 xaocen ReaderChrome）----
    // 左：48×48 返回；中：书名 / 阅读方式 / 当前章 / 本章+全书进度；右：不可点的模式图标。
    // 四行按 Flutter 的固定行格绝对定位在 78px 内（不再依赖 egui 嵌套 layout 的行高，
    // 后者会把最后一行顶出白底并叠到正文上）。每行仍用 egui Label 自带省略号截断。
    if chrome_visible {
        egui::Area::new(egui::Id::new("reader_top_chrome_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(top_rect.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(top_rect.size(), egui::Sense::hover());
                ui.painter().rect_filled(rect, 0.0, p.surface);
                let side = if is_desktop { 20.0 } else { 8.0 };
                let top = rect.top();
                let is_pdf = sess.format.is_pdf();
                // 返回按钮：IconButton(48×48)，左侧内边距 20。
                let back_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + side, top + 15.0),
                    egui::vec2(48.0, 48.0),
                );
                let back = ui.interact(
                    back_rect,
                    ui.id().with("reader_top_back_btn"),
                    egui::Sense::click(),
                );
                if back.hovered() {
                    ui.painter().rect_filled(
                        back_rect,
                        egui::Rounding::same(24.0),
                        p.primary.gamma_multiply(0.10),
                    );
                }
                widgets::paint_icon(
                    ui.painter(),
                    "back",
                    back_rect.center(),
                    tokens::ICON_SIZE,
                    p.on_surface,
                );
                if back.on_hover_text("返回书架").clicked() {
                    action = ReaderAction::Back;
                }
                // 右侧模式指示（padding12 + icon24）：点击可在 滚动 ⇄ 分页 间切换自动阅读方式。
                let icon_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.right() - side - 48.0, top + 15.0),
                    egui::vec2(48.0, 48.0),
                );
                let mode_icon = if sess.view_mode == ReaderViewMode::Paged {
                    "menu_book"
                } else {
                    "view_stream"
                };
                let mode_resp = ui.interact(
                    icon_rect,
                    ui.id().with("reader_top_mode_icon"),
                    egui::Sense::click(),
                );
                if mode_resp.hovered() {
                    ui.painter().rect_filled(
                        icon_rect,
                        egui::Rounding::same(24.0),
                        p.primary.gamma_multiply(0.10),
                    );
                }
                widgets::paint_icon(
                    ui.painter(),
                    mode_icon,
                    icon_rect.center(),
                    24.0,
                    p.on_surface_variant,
                );
                if mode_resp
                    .on_hover_text(format!(
                        "当前阅读方式：{}（点击切换）",
                        read_mode_label(sess)
                    ))
                    .clicked()
                {
                    sess.view_mode = match sess.view_mode {
                        ReaderViewMode::Paged => ReaderViewMode::Scroll,
                        ReaderViewMode::Scroll => ReaderViewMode::Paged,
                    };
                    crate::diag::log_line(&format!("mode: {:?} (toggled)", sess.view_mode));
                    auto_read.reset();
                    sess.last_interaction = Instant::now();
                    ctx.request_repaint();
                }
                // PDF 原有的 ＋ / ％ / − 保留在模式图标左侧。
                let controls_w = if is_pdf { 200.0 } else { 48.0 };
                if is_pdf {
                    let plus_rect = egui::Rect::from_min_size(
                        egui::pos2(icon_rect.left() - 52.0, top + 15.0),
                        egui::vec2(48.0, 48.0),
                    );
                    let minus_rect = egui::Rect::from_min_size(
                        egui::pos2(icon_rect.left() - 152.0, top + 15.0),
                        egui::vec2(48.0, 48.0),
                    );
                    let plus = ui.interact(
                        plus_rect,
                        ui.id().with("reader_pdf_zoom_in"),
                        egui::Sense::click(),
                    );
                    let minus = ui.interact(
                        minus_rect,
                        ui.id().with("reader_pdf_zoom_out"),
                        egui::Sense::click(),
                    );
                    for (r, symbol, hovered) in [
                        (plus_rect, "+", plus.hovered()),
                        (minus_rect, "-", minus.hovered()),
                    ] {
                        if hovered {
                            ui.painter().rect_filled(
                                r,
                                egui::Rounding::same(24.0),
                                p.primary.gamma_multiply(0.10),
                            );
                        }
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            symbol,
                            egui::FontId::proportional(22.0),
                            p.on_surface,
                        );
                    }
                    ui.painter().text(
                        egui::pos2(icon_rect.left() - 76.0, top + 39.0),
                        egui::Align2::CENTER_CENTER,
                        format!("{}%", (sess.pdf_zoom * 100.0).round() as i32),
                        egui::FontId::proportional(tokens::FONT_BODY_SMALL),
                        p.on_surface_variant,
                    );
                    if plus.clicked() {
                        sess.pdf_zoom = (sess.pdf_zoom + 0.1).clamp(0.5, 3.0);
                    }
                    if minus.clicked() {
                        sess.pdf_zoom = (sess.pdf_zoom - 0.1).clamp(0.5, 3.0);
                    }
                }
                // 中列：IconButton48 + gap4 后开始。
                let text_left = rect.left() + side + 48.0 + 4.0;
                let text_right = (rect.right() - side - controls_w).max(text_left + 80.0);
                let line_w = text_right - text_left;
                let put = |ui: &mut egui::Ui, dy: f32, h: f32, text: egui::RichText| {
                    let line_rect = egui::Rect::from_min_size(
                        egui::pos2(text_left, top + dy),
                        egui::vec2(line_w, h),
                    );
                    // egui 根 Area 的默认布局会居中 put 的 Label；用左对齐子 UI
                    // 强制 x 从 text_left 开始，同时保留 Label.truncate() 的省略号。
                    #[allow(deprecated)]
                    let mut line_ui = ui.child_ui(
                        line_rect,
                        egui::Layout::left_to_right(egui::Align::Center),
                        None,
                    );
                    line_ui.add(egui::Label::new(text).truncate());
                };
                // Flutter: 14px titleSmall / 11px labelSmall / 12? labelSmall / 2 / labelSmall。
                put(
                    ui,
                    3.0,
                    18.0,
                    egui::RichText::new(&sess.title)
                        .size(tokens::FONT_TITLE_SMALL)
                        .color(p.on_surface),
                );
                put(
                    ui,
                    21.0,
                    16.0,
                    egui::RichText::new(read_mode_label(sess))
                        .size(tokens::FONT_LABEL_SMALL)
                        .color(p.primary),
                );
                put(
                    ui,
                    37.0,
                    16.0,
                    egui::RichText::new(chapter_line(sess))
                        .size(tokens::FONT_LABEL_SMALL)
                        .color(p.on_surface_variant),
                );
                // 最后一行：左侧本章进度（无目录或非适用为空），右侧全书百分比；固定 y=64 中心。
                let progress_y = top + 64.0;
                let left_text = if sess.toc.is_empty() {
                    String::new()
                } else {
                    top_chapter_progress_text(sess)
                };
                if !left_text.is_empty() {
                    ui.painter().text(
                        egui::pos2(text_left, progress_y),
                        egui::Align2::LEFT_CENTER,
                        left_text,
                        egui::FontId::proportional(tokens::FONT_LABEL_SMALL),
                        p.on_surface_variant,
                    );
                }
                ui.painter().text(
                    egui::pos2(text_right, progress_y),
                    egui::Align2::RIGHT_CENTER,
                    format!("全书 {:.0}%", sess.progress_percent()),
                    egui::FontId::proportional(tokens::FONT_LABEL_SMALL),
                    p.on_surface_variant,
                );
            });
    }

    let mut bottom_action_taken = false;
    // ---- 底栏（Material surface + elevation4 + 圆角 + maxWidth；浮层，不占正文空间）----
    if chrome_visible {
        let radius = if is_desktop {
            tokens::RADIUS_LARGE
        } else {
            tokens::RADIUS_MEDIUM
        };
        egui::Area::new(egui::Id::new("reader_bottom_chrome_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(bottom_rect.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(bottom_rect.size(), egui::Sense::hover());
                let p = theme::current_palette(ui.ctx());
                // elevation 4 近似投影。
                ui.painter().rect_filled(
                    rect.translate(egui::vec2(0.0, 2.0)),
                    egui::Rounding::same(radius),
                    egui::Color32::from_rgba_unmultiplied(0, 0, 0, 46),
                );
                ui.painter()
                    .rect_filled(rect, egui::Rounding::same(radius), p.surface);

                // 「更多」里没有任何内容 → 按需求删除，保留 4 个动作（目录 / 自动 / Aa / 书签）。
                let item_w = rect.width() / 4.0;
                let auto_sel = auto_read.active;
                let items: [(&str, &str, bool); 4] = [
                    ("list", "目录", false),
                    (
                        if auto_sel { "pause_circle" } else { "auto" },
                        "自动",
                        auto_sel,
                    ),
                    ("text_fields", "Aa", false),
                    ("bookmark", "书签", false),
                ];
                for (i, (icon, label, selected)) in items.iter().enumerate() {
                    let item_rect = egui::Rect::from_min_size(
                        egui::pos2(rect.left() + item_w * i as f32, rect.top()),
                        egui::vec2(item_w, rect.height()),
                    );
                    // 在 Foreground Area 里直接对精确矩形做 interact：不嵌套 allocate_ui/child_ui，
                    // 也没有别的浮层抢命中（按钮点不到的问题不会再出现）。
                    let resp = ui.interact(
                        item_rect,
                        ui.id().with(("reader_bottom_item", i)),
                        egui::Sense::click(),
                    );
                    // In a real window the modal scrim (Foreground) can sit above the bottom
                    // chrome when another sheet is open. Raw pointer hit-testing keeps the
                    // buttons live at all times: one click closes the old sheet and opens the
                    // requested one (e.g. 目录) in the same frame. It also protects against
                    // ScrollArea / animation frames swallowing egui's clicked() edge.
                    // Forward raw hits only where the bottom button is actually visible over
                    // the dim scrim: beside a left drawer (x >= drawer width). Full-width bottom
                    // sheets cover the bar, so their own sliders/buttons must win every click.
                    let bottom_sheet_open = sess.show_settings
                        || sess.show_auto_hub
                        || sess.show_auto_settings;
                    let drawer_open = sess.show_toc || sess.show_bookmarks || sess.show_search;
                    let drawer_w = (screen.width() * 0.86).clamp(280.0, 360.0).min(screen.width());
                    let raw_hit = body_tap_pos
                        .map(|pt| {
                            item_rect.contains(pt)
                                && !bottom_sheet_open
                                && (!drawer_open || pt.x >= drawer_w)
                        })
                        .unwrap_or(false);
                    let hovered = resp.hovered() || ui.ctx().pointer_hover_pos().map(|pt| item_rect.contains(pt)).unwrap_or(false);
                    paint_bottom_chrome_item(ui, &p, item_rect, icon, label, *selected, hovered);
                    if resp.clicked() || raw_hit {
                        activate_bottom_action(sess, i);
                        bottom_action_taken = true;
                        sess.last_interaction = Instant::now();
                        ctx.request_repaint();
                    }
                }
            });
    }

    // ---- 自动阅读独立控制条（暂停 / 继续 / 停止），不受 chrome 显隐影响 ----
    // 对齐 xaocen ReaderAutomationOverlay（2026 main）：
    // 宽 maxWidth360(桌面)/全宽(窄屏)、surfaceContainerHighest 98%、圆角14、elevation3、
    // padding(14,4,6,4)、左侧 19px 阅读图标(primary) + 8 + labelLarge 单行状态文字，
    // 右侧 TextButton「暂停/继续」「停止」。不随 chrome 一起隐藏，始终可直接操作。
    // 运行中：与顶/底 chrome 一起在 2.5 秒无操作后自动隐藏；暂停时保留控制条，
    // 让用户仍能继续/停止。正文轻点唤醒 chrome 后控制条也一起回来。
    if auto_read.overlay_visible(chrome_visible) {
        let bar_w = if is_desktop {
            (screen.width() - 24.0).clamp(200.0, 360.0)
        } else {
            (screen.width() - 24.0).max(200.0)
        };
        let bar_h = 48.0f32;
        egui::Area::new(egui::Id::new("reader_autoread_bar"))
            .order(egui::Order::Foreground)
            .anchor(
                egui::Align2::CENTER_BOTTOM,
                // xaocen readerAutomationOverlayBottomInset = 62 + max(10, bottomSafe) + 12 = 84。
                egui::vec2(0.0, -(tokens::READER_BOTTOM_ITEM_HEIGHT + 10.0 + 12.0)),
            )
            .show(ctx, |ui| {
                let p = theme::current_palette(ui.ctx());
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(bar_w, bar_h), egui::Sense::hover());
                // elevation 3：轻投影。
                ui.painter().rect_filled(
                    rect.translate(egui::vec2(0.0, 2.0)),
                    egui::Rounding::same(14.0),
                    egui::Color32::from_rgba_unmultiplied(0, 0, 0, 34),
                );
                ui.painter().rect_filled(
                    rect,
                    egui::Rounding::same(14.0),
                    p.surface_container_high.gamma_multiply(0.98),
                );
                #[allow(deprecated)]
                let _ = ui.allocate_ui_at_rect(rect.shrink2(egui::vec2(0.0, 4.0)), |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(14.0);
                        let running = auto_read.running();
                        let label = if running {
                            match sess.view_mode {
                                ReaderViewMode::Scroll => format!(
                                    "自动阅读 · {} px/s",
                                    auto_read_prefs.vertical_speed
                                ),
                                ReaderViewMode::Paged => format!(
                                    "自动阅读 · {} 秒/页",
                                    auto_read_prefs.page_interval_seconds
                                ),
                            }
                        } else {
                            "自动阅读 · 暂停".to_string()
                        };
                        // 左侧始终是阅读方式图标（不是 ▶/⏸ 字符）。
                        let (irect, _) = ui.allocate_exact_size(
                            egui::vec2(19.0, 19.0),
                            egui::Sense::hover(),
                        );
                        widgets::paint_icon(
                            ui.painter(),
                            "menu_book",
                            irect.center(),
                            19.0,
                            p.primary,
                        );
                        ui.add_space(8.0);
                        // Expanded(label) + 右侧按钮：先占满剩余宽度再右对齐按钮。
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.add_space(6.0);
                                if widgets::text_button(ui, &p, "停止").clicked() {
                                    auto_read.stop();
                                    sess.last_interaction = Instant::now();
                                    ctx.request_repaint();
                                }
                                if auto_read.paused {
                                    if widgets::text_button(ui, &p, "继续").clicked() {
                                        auto_read.resume();
                                        sess.last_interaction = Instant::now();
                                        ctx.request_repaint();
                                    }
                                } else if running && widgets::text_button(ui, &p, "暂停").clicked() {
                                    auto_read.pause();
                                    sess.last_interaction = Instant::now();
                                    ctx.request_repaint();
                                }
                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(label)
                                                    .size(tokens::FONT_LABEL_LARGE)
                                                    .color(p.on_surface),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                            },
                        );
                    });
                });
            });
    }

    // 键盘 + 可绑定按键命令分发。
    dispatch_keys(ctx, store, sess, bindings, auto_read);

    // 真正的手动阅读操作会暂停自动阅读；自动控制按钮除外。运行前状态用于
    // 区分「继续/启动」和「其它手动操作」，避免点“继续”后又被立即暂停。
    let user_reading_input = body_tap_pos.is_some()
        || ctx.input(|i| {
            i.raw_scroll_delta.y.abs() > 0.01
                || i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { pressed: true, .. })
                })
        });
    if user_reading_input {
        sess.last_interaction = Instant::now();
    }
    crate::power::apply(
        prefs.screen_awake_mode,
        sess.last_interaction.elapsed(),
        prefs.screen_awake_inactivity_minutes,
    );
    if auto_was_running && auto_read.running() && user_reading_input {
        auto_read.pause();
        sess.last_interaction = Instant::now();
        *toast = Some("检测到手动操作，自动阅读已暂停".to_string());
        ctx.request_repaint();
    }

    // 自动阅读推进（每帧驱动 + 请求重绘以保持动画 / 计时）。
    // 阅读模式只决定自动阅读的驱动方式：连续滚动 vs 定时翻页。
    if auto_read.running() {
        match sess.view_mode {
            ReaderViewMode::Paged => {
                if auto_read.tick_paged(auto_read_prefs) {
                    if sess.format.is_pdf() {
                        sess.next_page();
                    } else {
                        sess.page_jump_scroll(true);
                    }
                    persist(store, sess);
                }
            }
            ReaderViewMode::Scroll => {
                let d = auto_read.tick_scroll(auto_read_prefs);
                if d > 0.0 {
                    sess.pending_scroll = Some(sess.scroll_offset + d);
                }
            }
        }
    }
    if auto_read.running() {
        // 帧节奏：连续滚动恒定 60fps（位移按真实 dt 累加，慢速时每帧不足 1px），
        // 定时翻页只在翻页时刻要一帧。
        //
        // 注意 `request_repaint_after` 内部会减掉 `predicted_dt`（夹到 ≥1/60s），
        // 所以这里把它加回去，让实际等待等于我们算出的节拍：
        // 否则 16.7ms 的请求会退化成「立即重绘」，帧率变成能画多快就多快。
        let wait = auto_read.next_frame_wait(auto_read_prefs, sess.view_mode);
        let pred = ctx.input(|i| i.predicted_dt.clamp(0.0, 0.05));
        ctx.request_repaint_after(wait + Duration::from_secs_f32(pred));
    } else if let Some(remaining) = auto_read.pause_overlay_remaining() {
        if !remaining.is_zero() {
            ctx.request_repaint_after(remaining);
        }
    }

    // 正文 + 信息栏。
    let (fg, bg) = theme::resolve_theme(ctx, prefs);
    // 背景不透明度：把纯色背景按 alpha 混合，拖动滑块即时可见。
    let bg_alpha = (prefs.background_opacity.clamp(0.0, 1.0) * 255.0) as u8;
    let bg_fill = egui::Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), bg_alpha);
    let minimal_info = auto_read.running() && prefs.show_auto_read_minimal_info;
    // 对齐 xaocen `_minimalReaderInfoVisible`：极简信息只在顶/底 chrome 隐藏时绘制；
    // 但位置始终保留 readerInfoRegionExtent(38)，因此显隐 chrome 不会导致正文跳动。
    let show_hidden_info = !chrome_visible
        && (!auto_read.running() || prefs.show_auto_read_minimal_info);
    let overlay_open_before = sess.show_settings
        || sess.show_auto_hub
        || sess.show_auto_settings
        || sess.show_toc
        || sess.show_bookmarks
        || sess.show_search;
    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(bg_fill))
        .show(ctx, |ui| {
            let _full_w = ui.available_width();

            // 顶部信息区域：固定 38px 高。chrome 可见时由顶栏覆盖（此处不画旧信息，
            // 避免和书名/模式/章节/进度重复）；隐藏后按设置绘制极简信息。
            if prefs.show_top_info_bar {
                // 顶部章节/本章进度与正文共用左右/顶部留白，避免窄窗口贴到窗口边框。
                let info_pad_left = prefs.padding_left.max(0.0);
                let info_pad_right = prefs.padding_right.max(0.0);
                let info_pad_top = prefs.padding_top.clamp(0.0, 12.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), tokens::READER_INFO_REGION),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        if show_hidden_info {
                            egui::Frame::none()
                                .inner_margin(egui::Margin {
                                    left: info_pad_left,
                                    right: info_pad_right,
                                    top: info_pad_top,
                                    bottom: 0.0,
                                })
                                .show(ui, |ui| {
                                    render_info_bar(ui, prefs, sess, true, fg, minimal_info);
                                });
                        }
                    },
                );
            }

            if sess.format.is_pdf() {
                // PDF：整页光栅化显示（不走文本重排）。
                render_pdf(ctx, ui, sess, prefs);
            } else {
                // 正文恒可滚动；按整块可用区域排版（chrome 是浮层，不参与布局）。
                let restore = sess.take_pending_restore();
                let avail = ui.available_size();
                let text_h = (avail.y - 8.0).max(120.0);
                // 尺寸/设置变化防抖：拖窗口、拖滑条、连点 −＋ 时不逐帧整书重排。
                sess.ensure_layout_debounced(ctx, prefs, avail.x, text_h);
                render_scroll(ctx, ui, prefs, sess, fg, restore);
            }

            // 下方提示信息（底部信息栏：时钟/电量占位/进度）已按需求删除：
            // 不渲染、不占高度；顶部信息栏保留在正文流内（仍受 show_top_info_bar 控制）。

            if !overlay_open_before {
                if let Some(pos) = body_tap_pos {
                    // 点在浮动顶/底栏矩形内（哪怕空白处）不切换；点在任何
                    // Foreground/Tooltip 浮层（自动条、toast、弹层）也不切换。
                    let on_chrome = chrome_visible
                        && (top_rect.contains(pos) || bottom_rect.contains(pos));
                    let on_overlay_layer = ctx
                        .layer_id_at(pos)
                        .map(|layer| layer.order != egui::Order::Background)
                        .unwrap_or(false);
                    // 右侧窄滚动条区域不算正文点击（点它应是滚动，不是开关 chrome）。
                    let on_scrollbar = pos.x > screen.right() - 18.0;
                    if !chrome_visible && bottom_rect.contains(pos) && !on_overlay_layer && !on_scrollbar {
                        // Chrome hidden (manual tap or auto-read timeout): the first tap on the
                        // remembered bottom-bar area wakes it and performs that action directly,
                        // so tapping where 「目录」 was never appears to do nothing.
                        let idx = (((pos.x - bottom_rect.left()) / (bottom_rect.width() / 4.0))
                            .floor() as i32)
                            .clamp(0, 3) as usize;
                        sess.show_controls = true;
                        sess.auto_hidden = false;
                        activate_bottom_action(sess, idx);
                        bottom_action_taken = true;
                        sess.last_interaction = Instant::now();
                        ctx.request_repaint();
                    } else if !on_chrome && !on_overlay_layer && !on_scrollbar {
                        sess.show_controls = !sess.show_controls;
                        sess.auto_hidden = false;
                        sess.last_interaction = Instant::now();
                        ctx.request_repaint();
                    }
                }
            }
        });

    // ---- 模态浮层（Order::Tooltip，盖在 chrome / 正文之上）：目录抽屉 / 书签 /
    // 自动阅读中心 / 自动阅读设置 / Aa 设置底部弹层。全部是浮层，不参与 CentralPanel
    // 布局 ⇒ 打开/关闭不会触发正文重排（点击目录不再卡顿）。----
    let overlay_open = overlay_open_before;
    if overlay_open {
        // 半透明遮罩：点浮层外部空白处关闭当前浮层；点在浮层矩形内部（哪怕空白）不关闭。
        let mut scrim_click_pos: Option<egui::Pos2> = None;
        // 遮罩放 Foreground（压在正文/chrome/自动条之上），真正的弹层在 Tooltip。
        // 不能与弹层同为 Tooltip：同层 Area 的命中顺序不稳定，曾导致弹层被遮罩吃掉点击
        // （界面变暗、按钮全都点不动）。
        let _ = egui::Area::new(egui::Id::new(format!("reader_modal_scrim_{}", sess.modal_epoch)))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(0, 0, 0, 96),
                );
                if resp.clicked() {
                    scrim_click_pos = ui.ctx().input(|i| i.pointer.interact_pos());
                }
            });
        let mut modal_rect: Option<egui::Rect> = None;
        if sess.show_settings {
            let (rect, import_font) = settings_sheet(ctx, prefs, sess, fonts, screen);
            modal_rect = Some(rect);
            if import_font {
                close_modals(sess);
                action = ReaderAction::ImportFont;
            }
        }
        if sess.show_auto_hub {
            modal_rect = Some(auto_hub_sheet(ctx, sess, auto_read, screen));
        }
        if sess.show_auto_settings {
            modal_rect = Some(auto_settings_sheet(
                ctx,
                store,
                sess,
                auto_read,
                auto_read_prefs,
                screen,
            ));
        }
        if sess.show_toc || sess.show_bookmarks || sess.show_search {
            // 如果这一帧刚由底栏点击打开了抽屉，则本帧的 click 已被消费，不能再被
            // 抽屉里的目录行当成「点了这一行」——窄窗口时抽屉盖住底栏点击点，
            // 会一打开目录就立即跳到某章（目录看起来没显示）。下一帧起恢复正常。
            modal_rect = Some(nav_drawer(ctx, store, sess, toast, screen, bottom_action_taken));
        }
        if let Some(pos) = scrim_click_pos {
            let inside = modal_rect.map(|r| r.contains(pos)).unwrap_or(false);
            if !inside && !bottom_action_taken {
                close_modals(sess);
            }
        }
    }

    // chrome 自动隐藏：**仅自动阅读推进中** 2.5 秒后隐藏；停止 / 暂停立即恢复显示。
    let auto_running = auto_read.running();
    if auto_running {
        if !sess.prev_auto_active {
            sess.last_interaction = Instant::now();
        }
        let elapsed = Instant::now().saturating_duration_since(sess.last_interaction);
        if should_auto_hide(true, sess.show_controls, elapsed) {
            sess.show_controls = false;
            sess.auto_hidden = true;
            ctx.request_repaint();
        } else if sess.show_controls {
            ctx.request_repaint_after(AUTO_HIDE_AFTER.saturating_sub(elapsed));
        }
    } else if sess.auto_hidden {
        sess.auto_hidden = false;
        sess.show_controls = true;
        ctx.request_repaint();
    }
    sess.prev_auto_active = auto_running;

    // 滚动模式也持久化进度：节流 3s + 位置没变就不写库（减少阅读时周期性 fsync 卡顿）。
    if !sess.format.is_pdf() {
        let now2 = Instant::now();
        if now2.saturating_duration_since(sess.last_persist) >= Duration::from_secs(3) {
            sess.last_persist = now2;
            let loc = sess.current_locator();
            if loc != sess.last_persisted_locator {
                persist(store, sess);
                sess.last_persisted_locator = loc;
            }
        }
    }

    // 若设置面板改了阅读模式，通知外层持久化。
    if action == ReaderAction::None && sess.view_mode != view_mode_before {
        action = ReaderAction::ViewModeChanged;
    }

    action
}

/// Execute one of the four bottom chrome actions (0 目录 / 1 自动 / 2 Aa / 3 书签).
/// Closing other panels first guarantees only one modal is active at a time.
fn activate_bottom_action(sess: &mut ReaderSession, index: usize) {
    // 每次打开弹层都换一个代数：弹层 Area/ScrollArea 的 Id 拼接它，
    // 避免复用上一次打开时的内部状态（第二次打开设置点不动的问题）。
    sess.modal_epoch = sess.modal_epoch.wrapping_add(1);
    match index {
        0 => {
            let on = !sess.show_toc;
            close_modals(sess);
            sess.show_toc = on;
            if on {
                sess.toc_scroll_pending = true;
            }
        }
        1 => {
            let on = !sess.show_auto_hub;
            close_modals(sess);
            sess.show_auto_hub = on;
        }
        2 => {
            let on = !sess.show_settings;
            close_modals(sess);
            sess.show_settings = on;
        }
        _ => {
            let on = !sess.show_bookmarks;
            close_modals(sess);
            sess.show_bookmarks = on;
        }
    }
}

/// 关闭阅读页所有模态浮层（设置 / 自动中心 / 自动设置 / 目录 / 书签 / 搜索）。
fn close_modals(sess: &mut ReaderSession) {
    sess.show_settings = false;
    sess.show_auto_hub = false;
    sess.show_auto_settings = false;
    sess.show_toc = false;
    sess.show_bookmarks = false;
    sess.show_search = false;
}

/// 底部弹层顶部的拖拽把手（装饰；点击遮罩关闭）。
fn sheet_handle(ui: &mut egui::Ui, p: &theme::Palette, width: f32) {
    let (hr, _) = ui.allocate_exact_size(egui::vec2(width, 18.0), egui::Sense::hover());
    ui.painter().rect_filled(
        egui::Rect::from_center_size(hr.center(), egui::vec2(32.0, 3.0)),
        egui::Rounding::same(2.0),
        p.on_surface_variant.gamma_multiply(0.65),
    );
}

/// xaocen 式「Aa 阅读设置」底部弹层：顶部圆角 28 + 把手 + 宽度上限 960 + 高度上限 90%。
fn settings_sheet(
    ctx: &egui::Context,
    prefs: &mut ReaderPreferences,
    sess: &mut ReaderSession,
    fonts: &[String],
    screen: egui::Rect,
) -> (egui::Rect, bool) {
    let p = theme::current_palette(ctx);
    let mut import_font = false;
    // 不再强制 min 320：窗口窄于 344 时也要完整留在屏幕内。窄屏收紧左右内边距，
    // 把更多宽度留给控件；具体控件自身在 widgets::slider_row 等内部再响应式重排。
    let sheet_w = (screen.width() - 24.0).clamp(200.0, 960.0).min(screen.width());
    let side = if screen.width() < 480.0 { 14.0 } else { 24.0 };
    let max_h = (screen.height() * 0.90).min(screen.height() - 8.0);
    let rect = egui::Area::new(egui::Id::new(format!("reader_settings_sheet_{}", sess.modal_epoch)))
        // ComboBox 的弹出列表固定为 Foreground。设置弹层也放在该层并在其后创建，
        // 这样字体下拉框能盖在设置内容上，而不是被 Tooltip 弹层遮住。
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(p.surface)
                .rounding(egui::Rounding {
                    nw: 28.0,
                    ne: 28.0,
                    sw: 0.0,
                    se: 0.0,
                })
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    p.outline_variant.gamma_multiply(0.6),
                ))
                .inner_margin(egui::Margin {
                    left: side,
                    right: side,
                    top: 10.0,
                    bottom: 18.0,
                })
                .show(ui, |ui| {
                    let inner_w = sheet_w - side * 2.0;
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    sheet_handle(ui, &p, inner_w);
                    // 标题 + 内容预算：标题与左栏固定，仅右栏内容在 settings_panel 内滚动。
                    let content_max_h = (max_h - 122.0).max(160.0);
                    let (_, import_requested) = super::settings_panel::show(
                        ui,
                        prefs,
                        &mut sess.settings_tab,
                        &mut sess.view_mode,
                        fonts,
                        &mut sess.font_chooser_open,
                        content_max_h,
                    );
                    import_font = import_requested;
                });
        })
        .response
        .rect;
    (rect, import_font)
}

/// 自动阅读驱动方式切换：向下滚动（按像素/秒）⇄ 按秒翻页（按秒/页）。
/// 放在自动中心与自动设置顶部，选择后立即作用于当前自动阅读会话并随本书持久化。
fn auto_mode_toggle(ui: &mut egui::Ui, p: &theme::Palette, mode: &mut ReaderViewMode) -> bool {
    let before = *mode;
    let mut idx = match mode {
        ReaderViewMode::Scroll => 0usize,
        ReaderViewMode::Paged => 1usize,
    };
    let labels = ["向下滚动", "按秒翻页"];
    if widgets::segmented(ui, p, &labels, &mut idx) {
        *mode = if idx == 0 {
            ReaderViewMode::Scroll
        } else {
            ReaderViewMode::Paged
        };
    }
    *mode != before
}

/// xaocen 式「自动」中心底部弹层：自动阅读（开/暂停/继续）+ 自动阅读设置。
fn auto_hub_sheet(
    ctx: &egui::Context,
    sess: &mut ReaderSession,
    auto_read: &mut AutoRead,
    screen: egui::Rect,
) -> egui::Rect {
    let p = theme::current_palette(ctx);
    let sheet_w = (screen.width() - 24.0).clamp(200.0, 520.0).min(screen.width());
    let side = if screen.width() < 400.0 { 12.0 } else { 16.0 };
    egui::Area::new(egui::Id::new(format!("reader_auto_hub_sheet_{}", sess.modal_epoch)))
        .order(egui::Order::Tooltip)
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(p.surface)
                .rounding(egui::Rounding {
                    nw: 28.0,
                    ne: 28.0,
                    sw: 0.0,
                    se: 0.0,
                })
                .inner_margin(egui::Margin {
                    left: side,
                    right: side,
                    top: 4.0,
                    bottom: 20.0,
                })
                .show(ui, |ui| {
                    let inner_w = sheet_w - side * 2.0;
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    sheet_handle(ui, &p, inner_w);
                    // 用户不必再翻到 Aa → 阅读行为：自动中心顶部直接切换驱动方式。
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("自动阅读方式")
                            .size(tokens::FONT_SETTINGS_BODY)
                            .color(p.on_surface_variant),
                    );
                    ui.add_space(6.0);
                    if auto_mode_toggle(ui, &p, &mut sess.view_mode) {
                        // 运行中切模式也从新模式的完整间隔/速度开始，避免沿用旧计时。
                        auto_read.reset();
                        ctx.request_repaint();
                    }
                    ui.add_space(8.0);
                    // 对齐 xaocen showReaderAutoHub：ListTile leading auto_stories_outlined /
                    // speed_rounded，无边框、无尾部箭头；running 之外的副标题相同。
                    let subtitle = if auto_read.running() {
                        "当前正在自动阅读"
                    } else {
                        "按当前速度滚动或翻页"
                    };
                    if widgets::list_tile_flat(ui, &p, "menu_book", "自动阅读", subtitle, false)
                        .clicked()
                    {
                        // 与 xaocen `_startAutoReadFromHub` 相同：运行中→暂停，暂停→继续，空闲→开始。
                        auto_read.toggle();
                        sess.show_auto_hub = false;
                        sess.last_interaction = Instant::now();
                        ctx.request_repaint();
                    }
                    if widgets::list_tile_flat(
                        ui,
                        &p,
                        "settings",
                        "自动阅读设置",
                        "速度与翻页间隔",
                        false,
                    )
                    .clicked()
                    {
                        sess.show_auto_hub = false;
                        sess.show_auto_settings = true;
                    }
                });
        })
        .response
        .rect
}

/// xaocen 式「自动阅读设置」底部弹层：状态 + 开始/暂停/继续/停止 + 当前模式对应参数。
/// 连续滚动（xaocen vertical）显示速度预设与 2–100 滑条；定时翻页显示间隔预设与 5–120 秒滑条。
fn auto_settings_sheet(
    ctx: &egui::Context,
    store: &Store,
    sess: &mut ReaderSession,
    auto_read: &mut AutoRead,
    auto_read_prefs: &mut AutoReadPreferences,
    screen: egui::Rect,
) -> egui::Rect {
    let p = theme::current_palette(ctx);
    let sheet_w = (screen.width() - 24.0).clamp(200.0, 560.0).min(screen.width());
    let side = if screen.width() < 480.0 { 16.0 } else { 24.0 };
    let mut prefs_changed = false;
    let rect = egui::Area::new(egui::Id::new(format!("reader_auto_settings_sheet_{}", sess.modal_epoch)))
        .order(egui::Order::Tooltip)
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(p.surface)
                .rounding(egui::Rounding {
                    nw: 24.0,
                    ne: 24.0,
                    sw: 0.0,
                    se: 0.0,
                })
                .inner_margin(egui::Margin {
                    left: side,
                    right: side,
                    top: 10.0,
                    bottom: 20.0,
                })
                .show(ui, |ui| {
                    let inner_w = sheet_w - side * 2.0;
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    sheet_handle(ui, &p, inner_w);
                    ui.label(
                        egui::RichText::new("自动阅读")
                            .size(tokens::FONT_SETTINGS_TITLE)
                            .strong()
                            .color(p.on_surface),
                    );
                    ui.add_space(4.0);
                    let running = auto_read.running();
                    let status = if running {
                        match sess.view_mode {
                            ReaderViewMode::Scroll => format!(
                                "自动阅读中 · {} px/s",
                                auto_read_prefs.vertical_speed
                            ),
                            ReaderViewMode::Paged => format!(
                                "自动翻页中 · {} 秒/页",
                                auto_read_prefs.page_interval_seconds
                            ),
                        }
                    } else if auto_read.active && auto_read.paused {
                        "自动阅读已暂停".to_string()
                    } else {
                        "自动阅读".to_string()
                    };
                    ui.label(
                        egui::RichText::new(status)
                            .size(14.0)
                            .color(if running { p.primary } else { p.on_surface }),
                    );
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new("自动阅读方式")
                            .size(tokens::FONT_SETTINGS_BODY)
                            .color(p.on_surface),
                    );
                    ui.add_space(6.0);
                    if auto_mode_toggle(ui, &p, &mut sess.view_mode) {
                        auto_read.reset();
                        ctx.request_repaint();
                    }
                    ui.add_space(14.0);
                    ui.horizontal_wrapped(|ui| {
                        if !auto_read.active {
                            if widgets::filled_button(ui, &p, "开始").clicked() {
                                auto_read.active = true;
                                auto_read.paused = false;
                                auto_read.reset();
                                ctx.request_repaint();
                            }
                        } else {
                            if auto_read.paused {
                                if widgets::filled_button(ui, &p, "继续").clicked() {
                                    auto_read.resume();
                                    ctx.request_repaint();
                                }
                            } else if widgets::filled_button(ui, &p, "暂停").clicked() {
                                auto_read.pause();
                                ctx.request_repaint();
                            }
                            ui.add_space(6.0);
                            if widgets::outlined_button(ui, &p, "停止").clicked() {
                                auto_read.stop();
                                ctx.request_repaint();
                            }
                        }
                    });
                    ui.add_space(14.0);
                    match sess.view_mode {
                        ReaderViewMode::Scroll => {
                            ui.label(
                                egui::RichText::new("滚动速度 · 像素/秒")
                                    .size(tokens::FONT_SETTINGS_BODY)
                                    .color(p.on_surface),
                            );
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                for (label, value) in [
                                    ("极慢", 2u32),
                                    ("慢", 10u32),
                                    ("中", 25u32),
                                    ("快", 50u32),
                                    ("极快", 100u32),
                                ] {
                                    let selected = auto_read_prefs.vertical_speed == value;
                                    let clicked =
                                        widgets::choice_chip(ui, &p, label, selected).clicked();
                                    if clicked && !selected {
                                        auto_read_prefs.vertical_speed = value;
                                        prefs_changed = true;
                                    }
                                }
                            });
                            ui.add_space(8.0);
                            let mut value = auto_read_prefs.vertical_speed as f32;
                            if widgets::slider_row(
                                ui,
                                &p,
                                "",
                                "滚动速度",
                                &mut value,
                                AutoReadPreferences::SPEED_MIN as f32
                                    ..=AutoReadPreferences::SPEED_MAX as f32,
                                1.0,
                                " px/s",
                            ) {
                                let next = (value.round() as u32).clamp(
                                    AutoReadPreferences::SPEED_MIN,
                                    AutoReadPreferences::SPEED_MAX,
                                );
                                if next != auto_read_prefs.vertical_speed {
                                    auto_read_prefs.vertical_speed = next;
                                    prefs_changed = true;
                                }
                            }
                            ui.add_space(4.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} px/s",
                                        auto_read_prefs.vertical_speed
                                    ))
                                    .size(tokens::FONT_SETTINGS_SMALL)
                                    .color(p.on_surface_variant),
                                );
                            });
                        }
                        ReaderViewMode::Paged => {
                            ui.label(
                                egui::RichText::new("翻页间隔")
                                    .size(tokens::FONT_SETTINGS_BODY)
                                    .color(p.on_surface),
                            );
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                for value in [5u32, 15, 30, 60, 120] {
                                    let label = format!("每 {} 秒", value);
                                    let selected =
                                        auto_read_prefs.page_interval_seconds == value;
                                    let clicked =
                                        widgets::choice_chip(ui, &p, &label, selected).clicked();
                                    if clicked && !selected {
                                        auto_read_prefs.page_interval_seconds = value;
                                        prefs_changed = true;
                                    }
                                }
                            });
                            ui.add_space(8.0);
                            let mut value = auto_read_prefs.page_interval_seconds as f32;
                            if widgets::slider_row(
                                ui,
                                &p,
                                "",
                                "翻页间隔",
                                &mut value,
                                AutoReadPreferences::INTERVAL_MIN as f32
                                    ..=AutoReadPreferences::INTERVAL_MAX as f32,
                                1.0,
                                " 秒",
                            ) {
                                let next = (value.round() as u32).clamp(
                                    AutoReadPreferences::INTERVAL_MIN,
                                    AutoReadPreferences::INTERVAL_MAX,
                                );
                                if next != auto_read_prefs.page_interval_seconds {
                                    auto_read_prefs.page_interval_seconds = next;
                                    prefs_changed = true;
                                }
                            }
                            ui.add_space(4.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} 秒/页",
                                        auto_read_prefs.page_interval_seconds
                                    ))
                                    .size(tokens::FONT_SETTINGS_SMALL)
                                    .color(p.on_surface_variant),
                                );
                            });
                        }
                    }
                });
        })
        .response
        .rect;
    if prefs_changed {
        let _ = store.save_auto_read(auto_read_prefs);
        ctx.request_repaint();
    }
    rect
}

/// 左侧浮层抽屉（目录 / 书签 / 搜索）：不改变 CentralPanel 宽度 ⇒ 开关不触发重排。
/// 目录列表本身再按视口虚拟化（1654 章也只画可见十几行）。
fn nav_drawer(
    ctx: &egui::Context,
    store: &Store,
    sess: &mut ReaderSession,
    toast: &mut Option<String>,
    screen: egui::Rect,
    suppress_click: bool,
) -> egui::Rect {
    let p = theme::current_palette(ctx);
    let w = (screen.width() * 0.86).clamp(280.0, 360.0).min(screen.width());
    egui::Area::new(egui::Id::new(format!("reader_nav_drawer_{}", sess.modal_epoch)))
        .order(egui::Order::Tooltip)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(w, screen.height()), egui::Sense::click());
            ui.painter().rect_filled(rect, 0.0, p.surface);
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(rect.right(), rect.top()),
                    egui::vec2(2.0, rect.height()),
                ),
                0.0,
                egui::Color32::from_rgba_unmultiplied(0, 0, 0, 42),
            );
            let inner = rect.shrink2(egui::vec2(16.0, 14.0));
            #[allow(deprecated)]
            let _ = ui.allocate_ui_at_rect(inner, |ui| {
                ui.set_width(inner.width());
                ui.set_height(inner.height());
                if sess.show_toc {
                    toc_section(ui, store, sess, suppress_click);
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(egui::Id::new(format!("reader_nav_scroll_{}", sess.modal_epoch)))
                        .max_height(ui.available_height())
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if sess.show_bookmarks {
                                bookmarks_section(ui, store, sess, toast);
                            }
                            if sess.show_search {
                                ui.separator();
                                search_section(ui, store, sess);
                            }
                        });
                }
            });
        })
        .response
        .rect
}

/// 目录区（虚拟化）：固定行高 34px，只渲染视口内章节。
fn default_fonts_root() -> std::path::PathBuf {
    // 与主数据目录保持一致：跨平台解析，不再依赖 $XDG_DATA_HOME / $HOME。
    youmeng_core::paths::resolve_data_root()
}

/// Paint one virtualized text row. Chapter headings use a larger galley and a second
/// sub-pixel shifted pass to synthesize bold weight (egui's built-in fonts have no bold
/// face; `.strong()` would only darken the colour).
fn paint_scroll_text_job(
    ui: &mut egui::Ui,
    job: egui::text::LayoutJob,
    row_w: f32,
    hh: f32,
    heading: bool,
    color: egui::Color32,
    bold_dx: f32,
) {
    if !heading {
        ui.label(job);
        return;
    }
    let galley = ui.fonts(|f| f.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(row_w, hh), egui::Sense::hover());
    ui.painter().galley(rect.min, galley.clone(), color);
    ui.painter()
        .galley(rect.min + egui::vec2(bold_dx, 0.0), galley, color);
}

/// 滚动正文渲染：整本扁平元素序列放在可滚动区，行内混排插图。
///
/// **虚拟化渲染**：只给视口（上下各 preload 像素）范围内的行创建 egui 控件并排版文本；
/// 视口外的行只用 `add_space` 保留高度。旧实现每帧为整本书的每一行（这本 380 万字
/// 的 EPUB 有 11.7 万行）都构建 LayoutJob + Label，是软件渲染下卡顿的主因。
/// 只解码视口附近的插图，远离视口的纹理会被释放。
fn render_scroll(
    _ctx: &egui::Context,
    ui: &mut egui::Ui,
    prefs: &ReaderPreferences,
    sess: &mut ReaderSession,
    fg: egui::Color32,
    restore: Option<usize>,
) {
    let full_w = ui.available_width();
    // 用「已应用」的排版参数渲染：防抖等待新排版期间，元素/行高/字号/边距仍配套一致，
    // 不会出现新字号塞进旧行高或新宽度重折行导致的重叠；只有颜色（fg）即时跟随主题。
    let cfg = sess
        .scroll_cfg
        .unwrap_or_else(|| super::paging::PageConfig::from_prefs(prefs, full_w, 1000.0));
    let pad_x = cfg.padding_left.max(0.0);
    let pad_y = cfg.padding_top.max(0.0);
    let usable_w = if sess.scroll_usable_w > 0.0 {
        sess.scroll_usable_w
    } else {
        cfg.usable_width()
    };
    let fmt = cfg.text_format(fg);

    // offset ↔ 元素坐标换算用的顶部内边距（与已应用排版一致）。
    sess.scroll_pad_top = pad_y;
    // 打开时的待恢复进度 → 一次性滚动目标。
    if let Some(loc) = restore {
        sess.restore_locator(loc);
    }
    // 兜底：元素被手工替换过（测试）时重建累计高度表。
    if sess.scroll_tops.len() != sess.scroll_elements.len() {
        sess.rebuild_scroll_metrics();
    }

    let elements = std::mem::take(&mut sess.scroll_elements);
    let row_tops = std::mem::take(&mut sess.scroll_tops);
    let total_h = sess.scroll_total_h;
    let preload = 600.0f32;

    // 只有存在一次性目标（翻页 / 跳转 / 自动阅读注入 / 恢复进度 / 重排）时才注入 offset；
    // 否则保持 ScrollArea 自身状态，滚轮 / 拖动 / 滚动条不会被覆盖。
    let pending = sess.pending_scroll.take();
    // `animated(false)`：程序化设置 offset 时不要让 egui 再起自己的滚动动画。
    // 我们按「够 1 像素才画一帧」的节奏自己推进（见 AutoRead::next_frame_delay），
    // egui 的动画目标一旦设上就会每帧 request_repaint，把帧率变成「能画多快画多快」，
    // 软件渲染下就是 CPU 打满（自动阅读滚动模式实测 400%+）。
    let mut area = egui::ScrollArea::vertical()
        .id_salt("reader_scroll")
        .animated(false);
    if let Some(y) = pending {
        area = area.vertical_scroll_offset(y);
    }
    let out = area.show_viewport(ui, |ui, viewport| {
        egui::Frame::none()
            .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if elements.is_empty() || row_tops.len() != elements.len() {
                    // 首次渐进排版进行中：显示占位提示而不是空白正文。
                    let p = theme::current_palette(ui.ctx());
                    ui.add_space((viewport.height() * 0.4).max(60.0));
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("正在排版…")
                                .size(theme::tokens::FONT_BODY_MEDIUM)
                                .color(p.on_surface_variant),
                        );
                    });
                    return;
                }
                // viewport 是 ScrollArea 内容坐标（含顶部 padding）。换算到元素坐标。
                let vis_top = viewport.top() - pad_y - preload;
                let vis_bottom = viewport.bottom() - pad_y + preload;
                let first = row_tops
                    .partition_point(|&t| t <= vis_top)
                    .saturating_sub(1)
                    .min(elements.len().saturating_sub(1));
                let end = row_tops
                    .partition_point(|&t| t < vis_bottom)
                    .min(elements.len());
                if end <= first {
                    ui.add_space(total_h.max(0.0));
                    return;
                }
                if first > 0 {
                    ui.add_space(row_tops[first]);
                }

                let mut keep: Vec<String> = Vec::new();
                for i in first..end {
                    let e = &elements[i];
                    match e {
                        super::paging::PageElement::TextRow {
                            start,
                            end,
                            height,
                            indent,
                            heading,
                        } => {
                            let s = (*start).min(sess.units.len());
                            let en = (*end).min(sess.units.len()).max(s);
                            let txt = String::from_utf16_lossy(&sess.units[s..en])
                                .replace('\u{FFFC}', "");
                            let hh = *height;
                            let indent = *indent;
                            let is_heading = *heading;
                            let row_w = (usable_w - indent).max(20.0);
                            let mut fmt = fmt.clone();
                            // Headings: bigger, bold synthetic pass, near-black on light pages
                            // (keep theme foreground on dark pages so they stay readable).
                            let heading_color = if (fg.r() as u16 + fg.g() as u16 + fg.b() as u16) < 390 {
                                egui::Color32::from_rgb(8, 8, 8)
                            } else {
                                fg
                            };
                            if is_heading {
                                fmt.font_id = egui::FontId::proportional(cfg.heading_font_px());
                                fmt.line_height = Some(cfg.heading_line_px());
                                fmt.color = heading_color;
                            }
                            let row_color = if is_heading { heading_color } else { fg };
                            let bold_dx = (cfg.heading_font_px() * 0.038).clamp(0.65, 0.95);
                            ui.allocate_ui_with_layout(
                                egui::vec2(usable_w, hh),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    if !txt.trim_end().is_empty() {
                                        let mut job = egui::text::LayoutJob::default();
                                        // First line of a paragraph is measured with the same
                                        // reduced wrap width and drawn shifted right by indent.
                                        job.wrap.max_width = row_w;
                                        job.append(&txt, 0.0, fmt);
                                        if indent > 0.5 {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(usable_w, hh),
                                                egui::Layout::left_to_right(egui::Align::Min),
                                                |ui| {
                                                    ui.add_space(indent);
                                                    ui.allocate_ui_with_layout(
                                                        egui::vec2(row_w, hh),
                                                        egui::Layout::top_down(egui::Align::Min),
                                                        |ui| {
                                                            paint_scroll_text_job(
                                                                ui, job, row_w, hh, is_heading,
                                                                row_color, bold_dx,
                                                            );
                                                        },
                                                    );
                                                },
                                            );
                                        } else {
                                            paint_scroll_text_job(
                                                ui, job, row_w, hh, is_heading, row_color, bold_dx,
                                            );
                                        }
                                    }
                                },
                            );
                        }
                        super::paging::PageElement::ImageBlock {
                            image_index,
                            height,
                            width,
                        } => {
                            let (path, alt) = match sess.epub_images.get(*image_index) {
                                Some(img) => (img.storage_path.clone(), img.alt.clone()),
                                None => (None, String::new()),
                            };
                            if let Some(p) = &path {
                                keep.push(p.clone());
                                if !sess.image_textures.contains_key(p) {
                                    let ppp = ui.ctx().pixels_per_point();
                                    if let Ok((tex, _, _)) =
                                        crate::image_util::load_image_texture_scaled(
                                            ui.ctx(),
                                            p,
                                            format!("epub_img_{image_index}"),
                                            (*width * ppp).max(1.0),
                                            (*height * ppp).max(1.0),
                                        )
                                    {
                                        sess.image_textures.insert(p.clone(), tex);
                                    }
                                }
                            }
                            let tex_id = path
                                .as_ref()
                                .and_then(|p| sess.image_textures.get(p))
                                .map(|t| t.id());
                            let (w, hh) = (*width, *height);
                            ui.allocate_ui_with_layout(
                                egui::vec2(usable_w, hh),
                                egui::Layout::top_down(egui::Align::Center),
                                |ui| match tex_id {
                                    Some(id) => {
                                        ui.add(egui::Image::new(
                                            egui::load::SizedTexture::new(
                                                id,
                                                egui::vec2(w, hh),
                                            ),
                                        ));
                                    }
                                    None => {
                                        ui.label(
                                            egui::RichText::new(format!("[图片缺失: {alt}]"))
                                                .italics()
                                                .size(12.0),
                                        );
                                    }
                                },
                            );
                        }
                    }
                }
                // 视口之后的剩余高度：用空白占位保持滚动条长度不变。
                let last = end - 1;
                let consumed = row_tops[last] + elements[last].height();
                if total_h > consumed {
                    ui.add_space(total_h - consumed);
                }
                // 释放远离视口的插图纹理（只保留当前预取范围内的）。
                if !sess.image_textures.is_empty() {
                    sess.image_textures.retain(|k, _| keep.iter().any(|p| p == k));
                }
            });
    });

    sess.scroll_elements = elements;
    sess.scroll_tops = row_tops;
    sess.scroll_total_h = total_h;
    sess.scroll_offset = out.state.offset.y;
}

/// PDF 整页渲染分支：按面板尺寸推导 scale、渲染当前页并缓存纹理（只保留当前页）。
fn render_pdf(ctx: &Context, ui: &mut egui::Ui, sess: &mut ReaderSession, _prefs: &ReaderPreferences) {
    #[cfg(not(feature = "pdf"))]
    {
        let _ = (ctx, sess, _prefs);
        ui.centered_and_justified(|ui| ui.label("当前构建未启用 PDF 支持（--no-default-features）"));
    }
    #[cfg(feature = "pdf")]
    {
        let _ = ctx;
        let avail = ui.available_size();
        if avail.x <= 8.0 || avail.y <= 8.0 {
            return;
        }
        let idx = sess.page_index;
        let Some(doc) = sess.pdf.as_ref() else {
            ui.centered_and_justified(|ui| ui.label("PDF 未加载"));
            return;
        };
        let size = match doc.page_size(idx) {
            Ok(s) => s,
            Err(e) => {
                ui.label(format!("读取页尺寸失败: {e}"));
                return;
            }
        };
        // 基础 scale：让整页适配可用区域，再乘以手动缩放倍率，最后 clamp 到 0.5–3.0。
        let base_w = (avail.x - 8.0) / size.width_pt;
        let base_h = (avail.y - 8.0) / size.height_pt;
        let base = base_w.min(base_h).max(0.05);
        let zoom = sess.pdf_zoom.clamp(0.5, 3.0);
        let scale = (base * zoom).clamp(0.5, 3.0);
        let key = (idx, scale.to_bits());

        // 缓存策略：只保留当前页当前 scale 的纹理，切页/换 scale 立即驱逐旧纹理。
        if !sess.pdf_textures.contains_key(&key) {
            sess.pdf_textures.clear();
            // 安全取用：此处 `sess.pdf` 一定有值（上方已 `else return`），但仍用 if let
            // 而非 `unwrap()`，杜绝任何「首帧后路径」panic 的可能。
            let render = match sess.pdf.as_ref() {
                Some(doc) => {
                    crate::pdf::load_page_texture(ctx, doc, idx, scale, format!("pdf_page_{idx}"))
                }
                None => {
                    ui.centered_and_justified(|ui| ui.label("PDF 未加载"));
                    return;
                }
            };
            match render {
                Ok((tex, _w, _h)) => {
                    sess.pdf_textures.insert(key, tex);
                }
                Err(e) => {
                    ui.label(format!("PDF 渲染失败: {e}"));
                    return;
                }
            }
        }

        if let Some(tex) = sess.pdf_textures.get(&key) {
            let ts = tex.size_vec2();
            let fit = (avail.x / ts.x).min(avail.y / ts.y).min(1.0);
            let disp = ts * fit;
            ui.add_space(((avail.y - disp.y) * 0.5).max(0.0) * 0.5);
            ui.vertical_centered(|ui| {
                ui.add(egui::Image::new(egui::load::SizedTexture::new(tex.id(), disp)));
            });
            // 不再在页面下方输出「第 x/y 页 · 渲染 …% (scale …)」调试式提示（按需求删除下方提示信息）。
        }
    }
}

/// 渲染顶/底信息栏：只显示「开关打开」且「槽位在本行」的条目。
fn render_info_bar(
    ui: &mut egui::Ui,
    prefs: &ReaderPreferences,
    sess: &ReaderSession,
    top: bool,
    fg: egui::Color32,
    _minimal: bool,
) {
    let mut left: Vec<String> = Vec::new();
    let mut center: Vec<String> = Vec::new();
    let mut right: Vec<String> = Vec::new();

    let push = |slot: InfoSlot, text: String, left: &mut Vec<String>, center: &mut Vec<String>, right: &mut Vec<String>| {
        match slot {
            InfoSlot::TopLeft | InfoSlot::BottomLeft => left.push(text),
            InfoSlot::TopCenter | InfoSlot::BottomCenter => center.push(text),
            InfoSlot::TopRight | InfoSlot::BottomRight => right.push(text),
        }
    };

    // 章节信息
    if prefs.show_chapter_info {
        if true {
            // 对齐 xaocen ReaderMinimalInfoLayer._chapterTitle：有章号时前缀「第 N 章」。
            if current_chapter_title(sess).is_some() {
                push(prefs.chapter_info_slot, chapter_line(sess), &mut left, &mut center, &mut right);
            }
        }
    }
    // 章节进度
    if prefs.show_chapter_progress_info {
        if true {
            push(prefs.chapter_progress_info_slot, chapter_progress_text(sess), &mut left, &mut center, &mut right);
        }
    }
    // 时钟
    if prefs.show_clock_info {
        if true {
            if let Some(t) = clock_text(prefs.time_display_mode) {
                push(prefs.clock_info_slot, t, &mut left, &mut center, &mut right);
            }
        }
    }
    // 电量（桌面端无电池，占位）
    if prefs.show_battery_info {
        if true {
            if let Some(text) = battery_text() {
                push(prefs.battery_info_slot, text, &mut left, &mut center, &mut right);
            }
        }
    }
    // 全书进度
    if prefs.show_whole_book_progress_info {
        if true {
            push(
                prefs.whole_book_progress_info_slot,
                format!("{:.1}%", sess.progress_percent()),
                &mut left,
                &mut center,
                &mut right,
            );
        }
    }
    // 对齐 xaocen 最新 ReaderMinimalInfoLayer：隐藏 chrome 后的极简信息不显示
    // 「当前页/总页数」（该项只属于可见顶栏的章节进度 / 旧版底栏），避免出现
    // 「第 1 章 …   本章 7%  1/5848」这种拥挤的数字串。偏好字段保留以兼容旧库。
    let _ = prefs.show_progress_info;
    // 分隔线槽位（仅决定分隔线画在哪个槽位对应位置，此处用是否开启的开关）。
    let show_divider = if top {
        prefs.show_top_info_divider
    } else {
        prefs.show_bottom_info_divider
    };

    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(left.join("  ")).size(12.0).color(fg));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(right.join("  ")).size(12.0).color(fg));
            if !center.is_empty() {
                ui.label(egui::RichText::new(center.join("  ")).size(12.0).color(fg));
            }
        });
    });
    if show_divider {
        ui.separator();
    }
    let _ = prefs.info_divider_slot;
}

fn current_chapter_title(sess: &ReaderSession) -> Option<String> {
    if sess.toc.is_empty() {
        return None;
    }
    let loc = sess.current_locator();
    let pp = sess.toc.partition_point(|e| e.start_char_offset <= loc);
    let idx = if pp == 0 { 0 } else { pp - 1 };
    Some(sess.toc[idx].title.clone())
}

fn chapter_progress_text(sess: &ReaderSession) -> String {
    if sess.toc.is_empty() {
        return String::new();
    }
    let loc = sess.current_locator();
    // 找到当前章与其下一章起点，算章内百分比。
    let mut start = 0usize;
    let mut end = sess.total_units();
    let pp = sess.toc.partition_point(|e| e.start_char_offset <= loc);
    if pp > 0 {
        start = sess.toc[pp - 1].start_char_offset;
        end = sess
            .toc
            .get(pp)
            .map(|n| n.start_char_offset)
            .unwrap_or(sess.total_units());
    }
    let span = end.saturating_sub(start).max(1);
    let pct = ((loc.saturating_sub(start)) as f64 / span as f64 * 100.0).clamp(0.0, 100.0);
    format!("本章 {pct:.0}%")
}

/// 从 `SystemTime` 取 UTC 时:分，按 `TimeDisplayMode` 格式化（无 tz crate，用 UTC）。
fn clock_text(mode: TimeDisplayMode) -> Option<String> {
    if mode == TimeDisplayMode::Hidden {
        return None;
    }
    let (h, m) = local_hour_minute();
    match mode {
        TimeDisplayMode::TwentyFour => Some(format!("{h:02}:{m:02}")),
        TimeDisplayMode::Twelve => {
            let ampm = if h < 12 { "AM" } else { "PM" };
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            Some(format!("{h12}:{m:02} {ampm}"))
        }
        TimeDisplayMode::Hidden => None,
    }
}

#[cfg(windows)]
fn local_hour_minute() -> (u32, u32) {
    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millisecond: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }
    let mut t: SystemTime = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    (t.hour as u32, t.minute as u32)
}

#[cfg(not(windows))]
fn local_hour_minute() -> (u32, u32) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let total_min = (secs / 60) % (24 * 60);
    ((total_min / 60) as u32, (total_min % 60) as u32)
}

#[cfg(windows)]
fn battery_text() -> Option<String> {
    #[repr(C)]
    struct SystemPowerStatus {
        ac_line_status: u8,
        battery_flag: u8,
        battery_life_percent: u8,
        reserved: u8,
        battery_life_time: u32,
        battery_full_life_time: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
    }
    let mut s: SystemPowerStatus = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut s) } == 0 {
        return None;
    }
    let pct = s.battery_life_percent;
    if s.battery_flag & 128 != 0 {
        return Some("电源".to_string());
    }
    if pct > 100 {
        return None;
    }
    Some(if s.ac_line_status == 1 {
        format!("电量 {pct}% · 充电")
    } else {
        format!("电量 {pct}%")
    })
}

#[cfg(not(windows))]
fn battery_text() -> Option<String> {
    None
}

/// 按键分发：把 `InputBindings` 里的键映射到命令并执行。
fn dispatch_keys(
    ctx: &Context,
    store: &Store,
    sess: &mut ReaderSession,
    bindings: &InputBindings,
    auto_read: &mut AutoRead,
) {
    for cmd in ReaderCommand::ALL {
        // 一个动作可绑定多个键；任一命中即执行一次。
        let Some(_) = bindings.keys(cmd).into_iter().find(|name| {
            Key::from_name(name)
                .map(|key| ctx.input(|i| i.key_pressed(key)))
                .unwrap_or(false)
        }) else {
            continue;
        };
        match cmd {
            ReaderCommand::PreviousPage => {
                if sess.format.is_pdf() {
                    sess.prev_page();
                } else {
                    sess.page_jump_scroll(false);
                }
                persist(store, sess);
            }
            ReaderCommand::NextPage => {
                if sess.format.is_pdf() {
                    sess.next_page();
                } else {
                    sess.page_jump_scroll(true);
                }
                persist(store, sess);
            }
            ReaderCommand::PreviousChapter => {
                if let Some(loc) = prev_chapter_locator(sess) {
                    sess.jump_to_locator(loc);
                    persist(store, sess);
                }
            }
            ReaderCommand::NextChapter => {
                if let Some(loc) = next_chapter_locator(sess) {
                    sess.jump_to_locator(loc);
                    persist(store, sess);
                }
            }
            ReaderCommand::ToggleReaderControls => {
                sess.show_controls = !sess.show_controls;
                if sess.show_controls {
                    sess.last_interaction = Instant::now();
                }
            }
            ReaderCommand::OpenToc => {
                sess.show_toc = !sess.show_toc;
                if sess.show_toc {
                    sess.modal_epoch = sess.modal_epoch.wrapping_add(1);
                    sess.toc_scroll_pending = true;
                }
            }
            ReaderCommand::ToggleAutoRead => {
                auto_read.toggle();
            }
        }
    }
}

fn prev_chapter_locator(sess: &ReaderSession) -> Option<usize> {
    let loc = sess.current_locator();
    let mut target = None;
    for e in &sess.toc {
        if e.start_char_offset < loc.saturating_sub(2) {
            target = Some(e.start_char_offset);
        } else {
            break;
        }
    }
    target
}

fn next_chapter_locator(sess: &ReaderSession) -> Option<usize> {
    let loc = sess.current_locator();
    sess.toc
        .iter()
        .find(|e| e.start_char_offset > loc)
        .map(|e| e.start_char_offset)
}

/// 目录区（虚拟化）：固定行高 34px，只渲染视口内章节。
fn toc_section(ui: &mut egui::Ui, store: &Store, sess: &mut ReaderSession, suppress_click: bool) {
    let p = theme::current_palette(ui.ctx());
    let n = sess.toc.len();
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("目录")
                .size(tokens::FONT_TITLE_LARGE)
                .strong()
                .color(p.on_surface),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!("共 {} 章", n))
                    .size(tokens::FONT_BODY_SMALL)
                    .color(p.on_surface_variant),
            );
        });
    });
    ui.add_space(8.0);
    if n == 0 {
        ui.label(
            egui::RichText::new("未识别到章节，仍可按页翻阅。")
                .size(tokens::FONT_BODY_MEDIUM)
                .color(p.on_surface_variant),
        );
        return;
    }
    let row_h = 34.0f32;
    let cur_loc = sess.current_locator();
    let cur_idx = sess
        .toc
        .partition_point(|e| e.start_char_offset <= cur_loc)
        .saturating_sub(1);
    let mut jump: Option<usize> = None;
    // Virtualized rows are painted by hand; ScrollArea may consume clicked() in a real window.
    // Read the raw primary click/release position and hit-test the painted row rect directly.
    let click_pos = if suppress_click {
        None
    } else {
        ui.ctx().input(|i| {
            if i.pointer.button_clicked(egui::PointerButton::Primary) {
                i.pointer.interact_pos()
            } else {
                None
            }
        })
    };
    let pointer_pos = ui.ctx().pointer_hover_pos();
    let avail_h = ui.available_height().max(80.0);
    let scroll_to_current = std::mem::take(&mut sess.toc_scroll_pending);
    let mut area = egui::ScrollArea::vertical()
        .id_salt(egui::Id::new(format!("reader_toc_scroll_v_{}", sess.modal_epoch)))
        .max_height(avail_h)
        .auto_shrink([false, false]);
    if scroll_to_current {
        let target = (cur_idx as f32 * row_h - avail_h * 0.45).max(0.0);
        area = area.vertical_scroll_offset(target);
    }
    area.show_viewport(ui, |ui, viewport| {
            let p = theme::current_palette(ui.ctx());
            let total_h = n as f32 * row_h;
            let first = ((viewport.min.y / row_h).floor() as usize).min(n);
            let last = (((viewport.max.y / row_h).ceil() as usize) + 1).min(n);
            if first > 0 {
                ui.add_space(first as f32 * row_h);
            }
            let width = ui.available_width().max(40.0);
            for idx in first..last {
                let e = &sess.toc[idx];
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(width, row_h), egui::Sense::click());
                let selected = idx == cur_idx;
                let direct_hover = pointer_pos.map(|pt| rect.contains(pt)).unwrap_or(false);
                if resp.hovered() || direct_hover {
                    ui.painter().rect_filled(
                        rect,
                        egui::Rounding::same(8.0),
                        p.surface_container_high.gamma_multiply(0.7),
                    );
                }
                let indent = 8.0 + e.level.max(0) as f32 * 12.0;
                let rect_text = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + indent, rect.top()),
                    egui::pos2(rect.right() - 8.0, rect.bottom()),
                );
                let (color, size, text) = if selected {
                    (p.primary, 14.5, format!("▶ {}", e.title))
                } else if e.level == 0 {
                    (p.on_surface, 14.5, e.title.clone())
                } else {
                    (p.on_surface_variant, 13.5, e.title.clone())
                };
                ui.painter().with_clip_rect(rect_text).text(
                    egui::pos2(rect_text.left(), rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    text,
                    egui::FontId::proportional(size),
                    color,
                );
                let direct_click = click_pos.map(|pt| rect.contains(pt)).unwrap_or(false);
                if resp.clicked() || direct_click {
                    jump = Some(e.start_char_offset);
                }
            }
            let consumed = last as f32 * row_h;
            if total_h > consumed {
                ui.add_space(total_h - consumed);
            }
        });
    if let Some(loc) = jump {
        sess.jump_to_locator(loc);
        persist(store, sess);
        sess.show_toc = false;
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
        let loc = sess.current_locator();
        let chapter = chapter_line_at(sess, loc);
        match store.insert_bookmark(sess.book_id, loc, Some(chapter.as_str())) {
            Ok(_) => *toast = Some(format!("已添加书签：{chapter}")),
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
    let p = theme::current_palette(ui.ctx());
    for (id, loc, note) in &marks {
        ui.horizontal(|ui| {
            let pct = (*loc as f64 / total as f64 * 100.0).clamp(0.0, 100.0);
            // New bookmarks persist the chapter label in `note`; old bookmarks without a
            // note still show the chapter computed from their locator.
            let chapter = match note {
                Some(n) if !n.is_empty() => n.clone(),
                _ => chapter_line_at(sess, *loc),
            };
            let label = format!("{chapter} · {pct:.0}%");
            // 章节标题可能很长：固定行内剩余宽度 + clip 截断，绝不超出书签抽屉边框。
            let del_w = 56.0;
            let row_w = (ui.available_width() - del_w - 8.0).max(60.0);
            let row_h = 26.0;
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(row_w, row_h), egui::Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(
                    rect,
                    egui::Rounding::same(6.0),
                    p.primary.gamma_multiply(0.08),
                );
            }
            let text_rect = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 6.0, rect.top()),
                egui::pos2(rect.right(), rect.bottom()),
            );
            ui.painter().with_clip_rect(text_rect).text(
                egui::pos2(rect.left() + 6.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                &label,
                egui::FontId::proportional(tokens::FONT_SETTINGS_BODY),
                if resp.hovered() { p.primary } else { p.on_surface },
            );
            if resp.clicked() {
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
        sess.jump_to_locator(loc);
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
        let search_source = sess.text_utf8();
        sess.search_hits = search_text(&search_source, &sess.search_query, 300);
    }
    ui.label(format!("命中 {} 处", sess.search_hits.len()));
    let mut jump: Option<usize> = None;
    for h in &sess.search_hits {
        if ui.add(egui::Button::new(&h.snippet).frame(false)).clicked() {
            jump = Some(h.start_char_offset);
        }
    }
    if let Some(loc) = jump {
        sess.jump_to_locator(loc);
        persist(store, sess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 自动阅读隐藏计时**仅在自动阅读推进中**生效；正常阅读永不自动隐藏。
    #[test]
    fn auto_hide_only_while_auto_read_running() {
        let long = Duration::from_secs(600);
        assert!(!should_auto_hide(false, true, long), "正常阅读不应自动隐藏");
        assert!(!should_auto_hide(false, false, long));
        assert!(!should_auto_hide(true, false, long), "已隐藏时无需再判定");
        assert!(!should_auto_hide(true, true, AUTO_HIDE_AFTER - Duration::from_millis(1)));
        assert!(should_auto_hide(true, true, AUTO_HIDE_AFTER));
        assert!(should_auto_hide(true, true, long));
        assert_eq!(AUTO_HIDE_AFTER, Duration::from_millis(2500));
    }

    /// 翻页必须算出正确的目标 offset（相邻页边界）。
    #[test]
    fn page_jump_computes_target_offset() {
        use crate::ui::paging::PageElement;
        let mut sess = ReaderSession::new(1, "t".to_string(), String::new(), 0);
        sess.scroll_pad_top = 10.0;
        // 三行文本：高度各 20 / 30 / 40。
        sess.scroll_elements = vec![
            PageElement::TextRow { start: 0, end: 10, height: 20.0, indent: 0.0, heading: false },
            PageElement::TextRow { start: 10, end: 20, height: 30.0, indent: 0.0, heading: false },
            PageElement::TextRow { start: 20, end: 30, height: 40.0, indent: 0.0, heading: false },
        ];
        // 两页：页边界 0 与 10。
        sess.pages = vec![(0, 10), (10, 30)];
        sess.scroll_offset = 0.0;
        assert!(sess.page_jump_scroll(true));
        assert_eq!(sess.page_index, 1);
        // 第 2 页起点 locator=10 → 该行顶边 = pad_top + 20 = 30。
        assert_eq!(sess.pending_scroll, Some(30.0));
        // 真实运行时渲染帧末会把 ScrollArea 的实际 offset 回写 scroll_offset。
        sess.scroll_offset = 30.0;
        assert!(sess.page_jump_scroll(false));
        assert_eq!(sess.page_index, 0);
        assert_eq!(sess.pending_scroll, Some(10.0));
        sess.scroll_offset = 10.0;
        // 首页再往前翻不动。
        assert!(!sess.page_jump_scroll(false));
    }

    /// 缓存的 row tops 二分查找必须与旧线性扫描等价（locator ↔ y 双向）。
    #[test]
    fn scroll_metrics_binary_search_matches_linear() {
        use crate::ui::paging::PageElement;
        let mut sess = ReaderSession::new(1, "t".to_string(), String::new(), 0);
        sess.scroll_pad_top = 10.0;
        sess.scroll_elements = vec![
            PageElement::TextRow { start: 0, end: 10, height: 20.0, indent: 0.0, heading: false },
            PageElement::TextRow { start: 10, end: 20, height: 30.0, indent: 0.0, heading: false },
            PageElement::TextRow { start: 20, end: 30, height: 40.0, indent: 0.0, heading: false },
        ];
        sess.rebuild_scroll_metrics();
        assert_eq!(sess.scroll_tops, vec![0.0, 20.0, 50.0]);
        assert_eq!(sess.scroll_total_h, 90.0);
        assert_eq!(sess.scroll_content_height(), 100.0);
        // y=下界、行内、行顶、越界。
        assert_eq!(sess.locator_for_scroll_y(0.0), 0);
        assert_eq!(sess.locator_for_scroll_y(29.9), 0);
        assert_eq!(sess.locator_for_scroll_y(30.0), 10);
        assert_eq!(sess.locator_for_scroll_y(59.9), 10);
        assert_eq!(sess.locator_for_scroll_y(60.0), 20);
        assert_eq!(sess.locator_for_scroll_y(9999.0), 20);
        // 反向：locator → 首个 start >= locator 的行顶边（含 pad）。
        assert_eq!(sess.scroll_y_for_locator(0), 10.0);
        assert_eq!(sess.scroll_y_for_locator(10), 30.0);
        assert_eq!(sess.scroll_y_for_locator(20), 60.0);
        assert_eq!(sess.scroll_y_for_locator(30), 100.0);
    }

    /// 回归：浮动 chrome 的点击命中与控制栏显隐。
    /// 用无头 egui 输入真实模拟指针事件，验证：
    /// - 点正文中部只切换 chrome 显隐（不会误触返回键）；
    /// - chrome 隐藏后再点正文可恢复显示；
    /// - 底栏浮层按钮（目录）在其矩形内可点；
    /// - 顶栏返回键只在自身矩形内触发；
    /// - 点顶栏空白处不切换显隐。
    #[test]
    fn floating_chrome_hit_test_and_toggle() {
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
        let ctx = Context::default();
        theme::install_cjk_fonts(&ctx);
        let store = Store::open_in_memory().unwrap();
        let mut text = String::new();
        for i in 0..80 {
            text.push_str(&format!("第{}段 测试正文，用来验证浮动控制栏的点击命中。\n", i + 1));
        }
        let mut sess = ReaderSession::new(1, "测试书".to_string(), text, 0);
        let mut prefs = ReaderPreferences::default();
        let mut toast: Option<String> = None;
        let fonts: Vec<String> = Vec::new();
        let mut ar_prefs = AutoReadPreferences::default();
        let mut auto_read = AutoRead::new();
        let bindings = InputBindings::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(960.0, 720.0));

        // 一帧处理一次 RawInput。点击拆成「按下帧 + 抬起帧」两帧（egui 的 clicked()
        // 在抬起帧判定）；若 events 含按下事件，本闭包自动补一个抬起帧并返回其结果。
        let mut frame = |events: Vec<Event>, sess: &mut ReaderSession, auto_read: &mut AutoRead| -> ReaderAction {
            let press = events.iter().find_map(|e| match e {
                Event::PointerButton { pos, button, pressed: true, .. } => Some((*pos, *button)),
                _ => None,
            });
            let mut action = ReaderAction::None;
            // egui 的 hover 命中基于上一帧的指针位置：按下前先单独跑一个 PointerMoved 帧。
            if let Some((pos, _)) = press {
                let raw0 = RawInput {
                    screen_rect: Some(screen),
                    events: vec![Event::PointerMoved(pos)],
                    ..Default::default()
                };
                let _ = ctx.run(raw0, |ctx| {
                    action = show(
                        ctx,
                        &store,
                        &mut prefs,
                        sess,
                        &mut toast,
                        &fonts,
                        &mut ar_prefs,
                        auto_read,
                        &bindings,
                    );
                });
            }
            let raw = RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                action = show(
                    ctx,
                    &store,
                    &mut prefs,
                    sess,
                    &mut toast,
                    &fonts,
                    &mut ar_prefs,
                    auto_read,
                    &bindings,
                );
            });
            if let Some((pos, button)) = press {
                let raw2 = RawInput {
                    screen_rect: Some(screen),
                    events: vec![Event::PointerButton {
                        pos,
                        button,
                        pressed: false,
                        modifiers: Modifiers::default(),
                    }],
                    ..Default::default()
                };
                let _ = ctx.run(raw2, |ctx| {
                    action = show(
                        ctx,
                        &store,
                        &mut prefs,
                        sess,
                        &mut toast,
                        &fonts,
                        &mut ar_prefs,
                        auto_read,
                        &bindings,
                    );
                });
            }
            action
        };
        let click = |pos: Pos2| -> Vec<Event> {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::default(),
                },
            ]
        };

        // 首帧：chrome 默认显示。
        frame(vec![], &mut sess, &mut auto_read);
        assert!(sess.show_controls, "初始应显示 chrome");
        assert!(!sess.show_toc);

        // 1) 点正文中部：切到隐藏；绝不能变成 Back。
        let a = frame(click(Pos2::new(480.0, 400.0)), &mut sess, &mut auto_read);
        assert_eq!(a, ReaderAction::None, "点正文不应触发返回");
        assert!(!sess.show_controls, "点正文应隐藏 chrome");

        // 2) 隐藏状态下再点正文：恢复显示。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let a = frame(click(Pos2::new(480.0, 400.0)), &mut sess, &mut auto_read);
        assert_eq!(a, ReaderAction::None);
        assert!(sess.show_controls, "再点正文应恢复 chrome");

        // 3) 底栏现在是 4 项：总宽 288，x0=336, item_w=72, y=679。
        //    目录中心 (372,679)：打开浮层抽屉（虚拟化目录），点遮罩关闭。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let a = frame(click(Pos2::new(372.0, 679.0)), &mut sess, &mut auto_read);
        assert_eq!(a, ReaderAction::None, "点底栏按钮不应触发返回");
        assert!(sess.show_toc, "点底栏「目录」应打开目录浮层");
        assert!(sess.show_controls, "点底栏按钮不应隐藏 chrome");
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(900.0, 400.0)), &mut sess, &mut auto_read);
        assert!(!sess.show_toc, "点遮罩应关闭目录浮层");

        // 4) 自动中心 (444,679)：只打开自动阅读中心弹层，不直接切换自动阅读。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(444.0, 679.0)), &mut sess, &mut auto_read);
        assert!(sess.show_auto_hub, "点「自动」应打开 xaocen 式自动阅读中心");
        assert!(!auto_read.active, "打开自动中心本身不应启动自动阅读");
        // 弹层第一项「自动阅读」中心约 (480,586)：点击 → 空闲状态下开始自动阅读并关闭中心。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(480.0, 586.0)), &mut sess, &mut auto_read);
        assert!(
            auto_read.active && auto_read.running(),
            "点自动中心里的「自动阅读」应开始自动阅读"
        );
        assert!(!sess.show_auto_hub, "选择后应关闭自动中心");
        // 手动点击正文应立即暂停，而不是继续推进。
        let _ = frame(click(Pos2::new(480.0, 400.0)), &mut sess, &mut auto_read);
        assert!(auto_read.paused, "手动操作阅读界面应暂停自动阅读");
        // 自动控制条（独立于 chrome）正常渲染一帧。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        auto_read.stop();
        assert!(!auto_read.active);
        // 再次打开自动中心，点第二项「自动阅读设置」(480,636) → 进入自动阅读设置弹层。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(444.0, 679.0)), &mut sess, &mut auto_read);
        assert!(sess.show_auto_hub);
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(480.0, 636.0)), &mut sess, &mut auto_read);
        assert!(sess.show_auto_settings, "点「自动阅读设置」应进入自动阅读设置弹层");
        assert!(!sess.show_auto_hub, "进入设置后自动中心应关闭");
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(480.0, 10.0)), &mut sess, &mut auto_read);
        assert!(!sess.show_auto_settings, "点遮罩应关闭自动阅读设置弹层");

        // 5) Aa (516,679)：打开底部弹层阅读设置；点遮罩关闭。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(516.0, 679.0)), &mut sess, &mut auto_read);
        assert!(sess.show_settings, "点 Aa 应打开阅读设置底部弹层");
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(480.0, 10.0)), &mut sess, &mut auto_read);
        assert!(!sess.show_settings, "点遮罩应关闭阅读设置");

        // 6) 书签 (588,679)：打开书签浮层抽屉；点遮罩关闭。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(588.0, 679.0)), &mut sess, &mut auto_read);
        assert!(sess.show_bookmarks, "点「书签」应打开书签浮层");
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(click(Pos2::new(900.0, 400.0)), &mut sess, &mut auto_read);
        assert!(!sess.show_bookmarks);

        // 7) 设置底部弹层（宽屏分支：宽度 960 内 912≥840，左侧分类栏 + 右侧内容）已在上面的 Aa 步骤渲染；
        //    再直接置 state 连续渲染两帧，确认宽屏布局稳定不 panic。
        sess.show_settings = true;
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let _ = frame(vec![], &mut sess, &mut auto_read);
        assert!(sess.show_settings);
        let _ = frame(click(Pos2::new(480.0, 10.0)), &mut sess, &mut auto_read);
        assert!(!sess.show_settings);

        // 4) 点顶栏空白处：不切换显隐、不返回。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let a = frame(click(Pos2::new(820.0, 40.0)), &mut sess, &mut auto_read);
        assert_eq!(a, ReaderAction::None);
        assert!(sess.show_controls, "点顶栏空白处不应隐藏 chrome");

        // 5) 点顶栏返回键（左上角图标中心约 (28,26)）：只在自身矩形内触发 Back。
        let _ = frame(vec![], &mut sess, &mut auto_read);
        let a = frame(click(Pos2::new(28.0, 26.0)), &mut sess, &mut auto_read);
        assert_eq!(a, ReaderAction::Back, "点返回键应返回书架");
    }
}
