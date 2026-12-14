//! 阅读页：真实字体行粒度分页 / 滚动两种模式、←/→ 与可绑定按键翻页、Aa 设置面板
//! （4 分类）、目录/书签/搜索、顶/底信息栏（按 45 设置项渲染）、自动阅读，
//! 以及进度持久化（UTF-16 偏移写回 `reading_progress`）。

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::text::LayoutJob;
use egui::{Context, Key};
use youmeng_core::prefs_ext::{AutoReadPreferences, InputBindings, ReaderCommand, ReaderViewMode};
use youmeng_core::search_text;
use youmeng_core::settings::{InfoSlot, ReaderPreferences, TimeDisplayMode};
use youmeng_core::store::Store;

use super::autorea::AutoRead;
use super::theme::{self, tokens};
use super::{widgets, ReaderSession};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReaderAction {
    None,
    Back,
    ViewModeChanged,
}

/// 保存当前进度到 `reading_progress`。
fn persist(store: &Store, sess: &ReaderSession) {
    let _ = store.update_progress(sess.book_id, sess.current_locator(), sess.progress_percent());
}

/// 底部 chrome 单项：直接 `allocate_exact_size` + painter 画图标与文字。
/// **不嵌套 `allocate_ui` / `child_ui`**（嵌套会导致点击落空）。返回是否被点击。
fn bottom_chrome_item(
    ui: &mut egui::Ui,
    p: &theme::Palette,
    w: f32,
    icon: &str,
    label: &str,
    selected: bool,
) -> bool {
    let h = tokens::READER_BOTTOM_ITEM_HEIGHT;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let fg = if selected {
        p.primary
    } else {
        p.on_surface_variant
    };
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(12.0),
            p.primary.gamma_multiply(0.08),
        );
    }
    ui.painter().text(
        egui::pos2(rect.center().x, rect.top() + h * 0.36),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(tokens::READER_BOTTOM_ICON),
        fg,
    );
    ui.painter().text(
        egui::pos2(rect.center().x, rect.top() + h * 0.76),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(tokens::FONT_LABEL_SMALL),
        fg,
    );
    resp.clicked()
}

/// 自动阅读进行中 chrome 的自动隐藏时长（对齐 xaocen `readerAutomationHideAfter = 2500ms`）。
pub const AUTO_HIDE_AFTER: Duration = Duration::from_millis(2500);

/// chrome 是否应因超时自动隐藏：**仅自动阅读推进中**才计时；正常阅读永不自动隐藏。
pub fn should_auto_hide(auto_running: bool, show_controls: bool, elapsed: Duration) -> bool {
    auto_running && show_controls && elapsed >= AUTO_HIDE_AFTER
}

/// 「第 N 章 标题」（无目录时回退页码）。
fn chapter_line(sess: &ReaderSession) -> String {
    if sess.toc.is_empty() {
        return format!(
            "第 {}/{} 页",
            sess.page_index + 1,
            sess.page_count().max(1)
        );
    }
    let loc = sess.current_locator();
    let mut idx = 0usize;
    for (i, e) in sess.toc.iter().enumerate() {
        if e.start_char_offset <= loc {
            idx = i;
        } else {
            break;
        }
    }
    format!("第 {} 章 {}", idx + 1, sess.toc[idx].title)
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &Context,
    store: &Store,
    prefs: &mut ReaderPreferences,
    sess: &mut ReaderSession,
    toast: &mut Option<String>,
    fonts: &[String],
    auto_read_prefs: &AutoReadPreferences,
    auto_read: &mut AutoRead,
    bindings: &InputBindings,
) -> ReaderAction {
    let mut action = ReaderAction::None;
    let view_mode_before = sess.view_mode;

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
    let is_desktop = ctx.screen_rect().width() >= tokens::DESKTOP_BREAKPOINT;

    // ---- 顶栏（对齐 xaocen：surface + 78 高 + inset；隐藏时保留高度，正文不重排）----
    egui::TopBottomPanel::top("reader_top_chrome")
        .frame(
            egui::Frame::none()
                .fill(if chrome_visible {
                    p.surface
                } else {
                    egui::Color32::TRANSPARENT
                })
                .inner_margin(egui::Margin {
                    left: 8.0,
                    right: 8.0,
                    top: 6.0,
                    bottom: 6.0,
                }),
        )
        .show(ctx, |ui| {
            ui.set_min_height(tokens::READER_TOP_CHROME_HEIGHT - 12.0);
            if !chrome_visible {
                return;
            }
            let p = theme::current_palette(ui.ctx());
            ui.horizontal(|ui| {
                if widgets::chrome_icon_button(ui, &p, "←", false)
                    .on_hover_text("返回书架")
                    .clicked()
                {
                    action = ReaderAction::Back;
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&sess.title)
                                    .size(tokens::FONT_TITLE_SMALL)
                                    .strong()
                                    .color(p.on_surface),
                            )
                            .truncate(),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(sess.view_mode.label())
                                .size(tokens::FONT_LABEL_SMALL)
                                .color(p.primary),
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(chapter_line(sess))
                                .size(tokens::FONT_BODY_SMALL)
                                .color(p.on_surface_variant),
                        )
                        .truncate(),
                    );
                    ui.horizontal(|ui| {
                        let left = if sess.toc.is_empty() {
                            format!(
                                "本章 {}/{} 页",
                                sess.page_index + 1,
                                sess.page_count().max(1)
                            )
                        } else {
                            chapter_progress_text(sess)
                        };
                        ui.label(
                            egui::RichText::new(left)
                                .size(tokens::FONT_LABEL_SMALL)
                                .color(p.on_surface_variant),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "全书 {:.1}%",
                                    sess.progress_percent()
                                ))
                                .size(tokens::FONT_LABEL_SMALL)
                                .color(p.on_surface_variant),
                            );
                        });
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // 模式指示图标：**不可点**（仅指示自动阅读驱动方式）。
                    let icon = if sess.view_mode == ReaderViewMode::Paged {
                        "📖"
                    } else {
                        "📜"
                    };
                    ui.label(
                        egui::RichText::new(icon)
                            .size(tokens::ICON_SIZE)
                            .color(p.on_surface_variant),
                    );
                    if sess.format.is_pdf() {
                        if widgets::chrome_icon_button(ui, &p, "＋", false).clicked() {
                            sess.pdf_zoom = (sess.pdf_zoom + 0.1).clamp(0.5, 3.0);
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "{}%",
                                (sess.pdf_zoom * 100.0).round() as i32
                            ))
                            .size(tokens::FONT_BODY_SMALL)
                            .color(p.on_surface_variant),
                        );
                        if widgets::chrome_icon_button(ui, &p, "－", false).clicked() {
                            sess.pdf_zoom = (sess.pdf_zoom - 0.1).clamp(0.5, 3.0);
                        }
                    }
                });
            });
        });

    // ---- 底栏（Material surface + elevation4 + 圆角 + maxWidth + SafeArea）----
    let radius = if is_desktop {
        tokens::RADIUS_LARGE
    } else {
        tokens::RADIUS_MEDIUM
    };
    egui::TopBottomPanel::bottom("reader_bottom_chrome")
        .frame(egui::Frame::none().inner_margin(egui::Margin {
            left: 12.0,
            right: 12.0,
            top: 0.0,
            bottom: 10.0,
        }))
        .show(ctx, |ui| {
            let full = ui.available_rect_before_wrap();
            let max_w = full.width().min(720.0);
            let x0 = full.center().x - max_w * 0.5;
            let bar_h = tokens::READER_BOTTOM_ITEM_HEIGHT;
            let bar_rect = egui::Rect::from_min_max(
                egui::pos2(x0, full.top()),
                egui::pos2(x0 + max_w, full.top() + bar_h),
            );
            // 无论是否显示都占位，避免 chrome 显隐导致正文重排。
            ui.set_min_height(bar_h);
            if !chrome_visible {
                return;
            }
            let p = theme::current_palette(ui.ctx());
            // elevation 4 近似投影。
            ui.painter().rect_filled(
                bar_rect.translate(egui::vec2(0.0, 2.0)),
                egui::Rounding::same(radius),
                egui::Color32::from_rgba_unmultiplied(0, 0, 0, 46),
            );
            ui.painter()
                .rect_filled(bar_rect, egui::Rounding::same(radius), p.surface);

            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal(|ui| {
                ui.add_space((x0 - full.left()).max(0.0));
                let item_w = max_w / 5.0;
                if bottom_chrome_item(ui, &p, item_w, "☰", "目录", sess.show_toc) {
                    sess.show_toc = !sess.show_toc;
                }
                let auto_sel = auto_read.active;
                if bottom_chrome_item(
                    ui,
                    &p,
                    item_w,
                    if auto_sel { "⏸" } else { "✨" },
                    "自动",
                    auto_sel,
                ) {
                    auto_read.toggle();
                }
                if bottom_chrome_item(ui, &p, item_w, "Aa", "Aa", sess.show_settings) {
                    sess.show_settings = !sess.show_settings;
                }
                if bottom_chrome_item(ui, &p, item_w, "🔖", "书签", sess.show_bookmarks) {
                    sess.show_bookmarks = !sess.show_bookmarks;
                }
                if bottom_chrome_item(ui, &p, item_w, "⋯", "更多", sess.show_search) {
                    sess.show_search = !sess.show_search;
                }
            });
        });

    // ---- 自动阅读独立控制条（暂停 / 继续 / 停止），不受 chrome 显隐影响 ----
    if auto_read.active {
        let bar_w = 240.0f32;
        let bar_h = 44.0f32;
        egui::Area::new(egui::Id::new("reader_autoread_bar"))
            .anchor(
                egui::Align2::CENTER_BOTTOM,
                egui::vec2(0.0, -(tokens::READER_BOTTOM_ITEM_HEIGHT + 34.0)),
            )
            .show(ctx, |ui| {
                let p = theme::current_palette(ui.ctx());
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(bar_w, bar_h), egui::Sense::hover());
                ui.painter().rect_filled(
                    rect.translate(egui::vec2(0.0, 2.0)),
                    egui::Rounding::same(22.0),
                    egui::Color32::from_rgba_unmultiplied(0, 0, 0, 46),
                );
                ui.painter().rect_filled(
                    rect,
                    egui::Rounding::same(22.0),
                    p.surface_container_high,
                );
                ui.allocate_ui_at_rect(rect, |ui| {
                    ui.horizontal_centered(|ui| {
                        if auto_read.paused {
                            if widgets::outlined_button(ui, &p, "继续").clicked() {
                                auto_read.resume();
                            }
                        } else if widgets::outlined_button(ui, &p, "暂停").clicked() {
                            auto_read.pause();
                        }
                        ui.add_space(8.0);
                        if widgets::filled_button(ui, &p, "停止").clicked() {
                            auto_read.stop();
                        }
                    });
                });
            });
    }

    // 右侧 Aa 设置面板（4 分类 Tab）。
    if sess.show_settings {
        egui::SidePanel::right("reader_settings_panel")
            .resizable(true)
            .default_width(340.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let _ = super::settings_panel::show(
                        ui,
                        prefs,
                        &mut sess.settings_tab,
                        &mut sess.view_mode,
                        fonts,
                    );
                });
            });
    }

    // 左侧导航面板：目录 / 书签 / 搜索。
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

    // 键盘 + 可绑定按键命令分发。
    dispatch_keys(ctx, store, sess, bindings, auto_read);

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
    if auto_read.active {
        ctx.request_repaint();
    }

    // 正文 + 信息栏。
    let (fg, bg) = theme::resolve_theme(prefs);
    // 背景不透明度：把纯色背景按 alpha 混合，拖动滑块即时可见。
    let bg_alpha = (prefs.background_opacity.clamp(0.0, 1.0) * 255.0) as u8;
    let bg_fill = egui::Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), bg_alpha);
    let minimal_info = auto_read.active && prefs.show_auto_read_minimal_info;
    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(bg_fill))
        .show(ctx, |ui| {
            // 点按正文切换 chrome 显隐：交互区**注册在 ScrollArea 之前（底层）**，
            // ScrollArea 内容只 Sense::drag，不会吞掉纯点击；弃用全局 any_click。
            let body_rect = ui.max_rect();
            let body_resp = ui.interact(
                body_rect,
                egui::Id::new("reader_body_toggle"),
                egui::Sense::click(),
            );

            let _full_w = ui.available_width();

            // 顶部信息栏。
            if prefs.show_top_info_bar {
                render_info_bar(ui, prefs, sess, true, fg, minimal_info);
            }

            let bar_h = |prefs: &ReaderPreferences| {
                let mut h = 0.0;
                if prefs.show_top_info_bar {
                    h += 22.0;
                }
                if prefs.show_bottom_info_bar {
                    h += 22.0;
                }
                h
            };

            if sess.format.is_pdf() {
                // PDF：整页光栅化显示（不走文本重排）。
                render_pdf(ctx, ui, sess, prefs);
            } else {
                // 正文恒可滚动；仍按面板尺寸测量分页，产出页边界供翻页键使用。
                let restore = sess.take_pending_restore();
                let avail = ui.available_size();
                let text_h = (avail.y - bar_h(prefs) - 40.0).max(120.0);
                sess.ensure_measured(ctx, prefs, avail.x, text_h);
                render_scroll(ctx, ui, prefs, sess, fg, restore);
            }

            // 底部信息栏。
            if prefs.show_bottom_info_bar {
                render_info_bar(ui, prefs, sess, false, fg, minimal_info);
            }

            if body_resp.clicked() {
                sess.show_controls = !sess.show_controls;
                sess.auto_hidden = false;
                sess.last_interaction = Instant::now();
                ctx.request_repaint();
            }
        });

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

    // 滚动模式也持久化进度（last_persist 节流，避免每帧写库）。
    if !sess.format.is_pdf() {
        let now2 = Instant::now();
        if now2.saturating_duration_since(sess.last_persist) >= Duration::from_secs(2) {
            sess.last_persist = now2;
            persist(store, sess);
        }
    }

    // 若设置面板改了阅读模式，通知外层持久化。
    if action == ReaderAction::None && sess.view_mode != view_mode_before {
        action = ReaderAction::ViewModeChanged;
    }

    action
}

fn default_fonts_root() -> std::path::PathBuf {
    // 与主数据目录保持一致：跨平台解析，不再依赖 $XDG_DATA_HOME / $HOME。
    youmeng_core::paths::resolve_data_root()
}

#[allow(dead_code)]
/// 分页模式正文渲染（stage10 起正文恒可滚动，此函数保留备用）。
/// 只解码 / 缓存当前页出现的图片（切页驱逐旧纹理）。
fn render_paged(
    ui: &mut egui::Ui,
    prefs: &ReaderPreferences,
    sess: &mut ReaderSession,
    fg: egui::Color32,
    avail_w: f32,
) {
    let pad_x = prefs.padding_left.max(0.0);
    let pad_y = prefs.padding_top.max(0.0);
    let cfg = super::paging::PageConfig::from_prefs(
        prefs,
        avail_w,
        ui.available_height().max(120.0),
    );
    let usable_w = (avail_w - pad_x - prefs.padding_right.max(0.0)).max(40.0);
    let fmt = cfg.text_format(fg);

    let idx = sess.page_index;
    let elements = if idx < sess.page_layouts.len() {
        std::mem::take(&mut sess.page_layouts[idx].elements)
    } else {
        Vec::new()
    };

    // 内存策略：本页需要的图片路径集合；不在集合里的纹理立即驱逐。
    let mut keep: Vec<String> = Vec::new();
    for e in &elements {
        if let super::paging::PageElement::ImageBlock { image_index, .. } = e {
            if let Some(img) = sess.epub_images.get(*image_index) {
                if let Some(p) = &img.storage_path {
                    keep.push(p.clone());
                }
            }
        }
    }
    sess.image_textures.retain(|k, _| keep.contains(k));

    egui::Frame::none()
        .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for e in &elements {
                match e {
                    super::paging::PageElement::TextRow {
                        start,
                        end,
                        height,
                    } => {
                        let s = (*start).min(sess.units.len());
                        let en = (*end).min(sess.units.len()).max(s);
                        let txt = String::from_utf16_lossy(&sess.units[s..en])
                            .replace('\u{FFFC}', "");
                        let h = *height;
                        let fmt = fmt.clone();
                        ui.allocate_ui_with_layout(
                            egui::vec2(usable_w, h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                if !txt.trim_end().is_empty() {
                                    let mut job = LayoutJob::default();
                                    job.wrap.max_width = usable_w;
                                    job.append(&txt, 0.0, fmt);
                                    ui.label(job);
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
                        // 只在落到当前页时才解码。
                        if let Some(p) = &path {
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
                        let (w, h) = (*width, *height);
                        ui.allocate_ui_with_layout(
                            egui::vec2(usable_w, h),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| match tex_id {
                                Some(id) => {
                                    ui.add(egui::Image::new(
                                        egui::load::SizedTexture::new(id, egui::vec2(w, h)),
                                    ));
                                }
                                None => {
                                    // 无图 / 解码失败：回退 alt 文本。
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
        });

    if idx < sess.page_layouts.len() {
        sess.page_layouts[idx].elements = elements;
    }
}

/// 滚动模式正文渲染：整本扁平元素序列放进可滚动区，行内混排插图。
/// 只解码视口（含上下预取缓冲）附近的图片，其余仅占位保留高度。
fn render_scroll(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    prefs: &ReaderPreferences,
    sess: &mut ReaderSession,
    fg: egui::Color32,
    restore: Option<usize>,
) {
    let pad_x = prefs.padding_left.max(0.0);
    let pad_y = prefs.padding_top.max(0.0);
    let full_w = ui.available_width();
    let viewport_h = ui.available_height();
    let cfg = super::paging::PageConfig::from_prefs(prefs, full_w, 1000.0);
    let usable_w = (full_w - pad_x - prefs.padding_right.max(0.0)).max(40.0);
    let fmt = cfg.text_format(fg);

    sess.ensure_scroll_layout(ctx, prefs, full_w);
    // offset ↔ 元素坐标换算用的顶部内边距。
    sess.scroll_pad_top = pad_y;
    // 打开时的待恢复进度 → 一次性滚动目标。
    if let Some(loc) = restore {
        sess.restore_locator(loc);
    }

    let elements = std::mem::take(&mut sess.scroll_elements);
    let offset = sess.scroll_offset;
    let preload = 400.0f32;

    // 只有存在一次性目标（翻页 / 跳转 / 自动阅读注入 / 恢复进度）时才注入 offset；
    // 否则保持 ScrollArea 自身状态，滚轮 / 拖动 / 滚动条不会被覆盖。
    let pending = sess.pending_scroll.take();
    let mut area = egui::ScrollArea::vertical().id_salt("reader_scroll");
    if let Some(y) = pending {
        area = area.vertical_scroll_offset(y);
    }
    let out = area.show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut y = 0.0f32;
                    for e in &elements {
                        let h = e.height();
                        match e {
                            super::paging::PageElement::TextRow {
                                start,
                                end,
                                height,
                            } => {
                                let s = (*start).min(sess.units.len());
                                let en = (*end).min(sess.units.len()).max(s);
                                let txt = String::from_utf16_lossy(&sess.units[s..en])
                                    .replace('\u{FFFC}', "");
                                let hh = *height;
                                let fmt = fmt.clone();
                                ui.allocate_ui_with_layout(
                                    egui::vec2(usable_w, hh),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        if !txt.trim_end().is_empty() {
                                            let mut job = LayoutJob::default();
                                            job.wrap.max_width = usable_w;
                                            job.append(&txt, 0.0, fmt);
                                            ui.label(job);
                                        }
                                    },
                                );
                            }
                            super::paging::PageElement::ImageBlock {
                                image_index,
                                height,
                                width,
                            } => {
                                let visible =
                                    y + h >= offset - preload && y <= offset + viewport_h + preload;
                                if visible {
                                    let (path, alt) = match sess.epub_images.get(*image_index) {
                                        Some(img) => (img.storage_path.clone(), img.alt.clone()),
                                        None => (None, String::new()),
                                    };
                                    if let Some(p) = &path {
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
                                                    egui::RichText::new(format!(
                                                        "[图片缺失: {alt}]"
                                                    ))
                                                    .italics()
                                                    .size(12.0),
                                                );
                                            }
                                        },
                                    );
                                } else {
                                    // 视口外：仅占位保留高度，不解码。
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(usable_w, h),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |_ui| {},
                                    );
                                }
                            }
                        }
                        y += h;
                    }
                });
        });

    sess.scroll_elements = elements;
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
            ui.label(
                egui::RichText::new(format!(
                    "第 {} / {} 页 · 渲染 {:.0}% (scale {:.2})",
                    idx + 1,
                    sess.pdf_page_count,
                    scale * 100.0,
                    scale
                ))
                .size(11.0)
                .weak(),
            );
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
    minimal: bool,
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

    // 自动阅读极简信息：只显示「本章 + 全书 %」，其余开关全部略过。
    if minimal {
        if let Some(title) = current_chapter_title(sess) {
            left.push(title);
        }
        right.push(format!("{:.1}%", sess.progress_percent()));
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(left.join("  ")).size(12.0).color(fg));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(right.join("  ")).size(12.0).color(fg));
            });
        });
        if !top && prefs.show_bottom_info_divider {
            ui.separator();
        }
        return;
    }

    // 章节信息
    if prefs.show_chapter_info {
        let is_top = matches!(prefs.chapter_info_slot, InfoSlot::TopLeft | InfoSlot::TopCenter | InfoSlot::TopRight);
        if is_top == top {
            if let Some(title) = current_chapter_title(sess) {
                push(prefs.chapter_info_slot, title, &mut left, &mut center, &mut right);
            }
        }
    }
    // 章节进度
    if prefs.show_chapter_progress_info {
        let is_top = matches!(prefs.chapter_progress_info_slot, InfoSlot::TopLeft | InfoSlot::TopCenter | InfoSlot::TopRight);
        if is_top == top {
            push(prefs.chapter_progress_info_slot, chapter_progress_text(sess), &mut left, &mut center, &mut right);
        }
    }
    // 时钟
    if prefs.show_clock_info {
        let is_top = matches!(prefs.clock_info_slot, InfoSlot::TopLeft | InfoSlot::TopCenter | InfoSlot::TopRight);
        if is_top == top {
            if let Some(t) = clock_text(prefs.time_display_mode) {
                push(prefs.clock_info_slot, t, &mut left, &mut center, &mut right);
            }
        }
    }
    // 电量（桌面端无电池，占位）
    if prefs.show_battery_info {
        let is_top = matches!(prefs.battery_info_slot, InfoSlot::TopLeft | InfoSlot::TopCenter | InfoSlot::TopRight);
        if is_top == top {
            push(prefs.battery_info_slot, "🔋 —".to_string(), &mut left, &mut center, &mut right);
        }
    }
    // 全书进度
    if prefs.show_whole_book_progress_info {
        let is_top = matches!(prefs.whole_book_progress_info_slot, InfoSlot::TopLeft | InfoSlot::TopCenter | InfoSlot::TopRight);
        if is_top == top {
            push(
                prefs.whole_book_progress_info_slot,
                format!("{:.1}%", sess.progress_percent()),
                &mut left,
                &mut center,
                &mut right,
            );
        }
    }
    // 进度信息（页码）
    if prefs.show_progress_info {
        let txt = format!("{}/{}", sess.page_index + 1, sess.page_count().max(1));
        if top {
            right.push(txt);
        } else {
            center.push(txt);
        }
    }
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
    let mut title = &sess.toc[0].title;
    for e in &sess.toc {
        if e.start_char_offset <= loc {
            title = &e.title;
        } else {
            break;
        }
    }
    Some(title.clone())
}

fn chapter_progress_text(sess: &ReaderSession) -> String {
    if sess.toc.is_empty() {
        return String::new();
    }
    let loc = sess.current_locator();
    // 找到当前章与其下一章起点，算章内百分比。
    let mut start = 0usize;
    let mut end = sess.total_units();
    for (i, e) in sess.toc.iter().enumerate() {
        if e.start_char_offset <= loc {
            start = e.start_char_offset;
            end = sess
                .toc
                .get(i + 1)
                .map(|n| n.start_char_offset)
                .unwrap_or(sess.total_units());
        }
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
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let total_min = (secs / 60) % (24 * 60);
    let h = (total_min / 60) as u32;
    let m = (total_min % 60) as u32;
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

/// 按键分发：把 `InputBindings` 里的键映射到命令并执行。
fn dispatch_keys(
    ctx: &Context,
    store: &Store,
    sess: &mut ReaderSession,
    bindings: &InputBindings,
    auto_read: &mut AutoRead,
) {
    for cmd in ReaderCommand::ALL {
        let name = bindings.binding(cmd);
        let Some(key) = Key::from_name(&name) else {
            continue;
        };
        let pressed = ctx.input(|i| i.key_pressed(key));
        if !pressed {
            continue;
        }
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
            ReaderCommand::PreviousChapter if name == "PageUp" => {
                // stage10：PageUp 默认绑定改为「跳到上一页边界」（与 xaocen 一致）；
                // 改绑到其它键即恢复上一章。
                if sess.format.is_pdf() {
                    sess.prev_page();
                } else {
                    sess.page_jump_scroll(false);
                }
                persist(store, sess);
            }
            ReaderCommand::NextChapter if name == "PageDown" => {
                if sess.format.is_pdf() {
                    sess.next_page();
                } else {
                    sess.page_jump_scroll(true);
                }
                persist(store, sess);
            }
            ReaderCommand::PreviousChapter => {
                if let Some(loc) = prev_chapter_locator(sess) {
                    sess.goto_locator(loc);
                    persist(store, sess);
                }
            }
            ReaderCommand::NextChapter => {
                if let Some(loc) = next_chapter_locator(sess) {
                    sess.goto_locator(loc);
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
        if ui.add(egui::Button::new(&h.snippet).frame(false)).clicked() {
            jump = Some(h.start_char_offset);
        }
    }
    if let Some(loc) = jump {
        sess.goto_locator(loc);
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
            PageElement::TextRow { start: 0, end: 10, height: 20.0 },
            PageElement::TextRow { start: 10, end: 20, height: 30.0 },
            PageElement::TextRow { start: 20, end: 30, height: 40.0 },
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
}
