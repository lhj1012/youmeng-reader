//! 阅读页：真实字体行粒度分页 / 滚动两种模式、←/→ 与可绑定按键翻页、Aa 设置面板
//! （4 分类）、目录/书签/搜索、顶/底信息栏（按 45 设置项渲染）、自动阅读，
//! 以及进度持久化（UTF-16 偏移写回 `reading_progress`）。

use std::time::{SystemTime, UNIX_EPOCH};

use egui::text::LayoutJob;
use egui::{Context, Key};
use youmeng_core::book::BookFormat;
use youmeng_core::prefs_ext::{AutoReadPreferences, InputBindings, ReaderCommand, ReaderViewMode};
use youmeng_core::search_text;
use youmeng_core::settings::{InfoSlot, ReaderPreferences, TextAlignment, TimeDisplayMode};
use youmeng_core::store::Store;

use super::autorea::AutoRead;
use super::{theme, ReaderSession};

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

    // 顶部工具栏（可被 ToggleReaderControls 隐藏）。
    if sess.show_controls {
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
                }
                if ui.selectable_label(sess.show_search, "搜索").clicked() {
                    sess.show_search = !sess.show_search;
                }
                if ui.button("Aa 设置").clicked() {
                    sess.show_settings = !sess.show_settings;
                }
                let aa = if auto_read.active { "停止自动阅读" } else { "自动阅读" };
                if ui.button(aa).clicked() {
                    auto_read.toggle();
                }
                if sess.format.is_pdf() {
                    ui.separator();
                    if ui.button("－").on_hover_text("缩小 PDF").clicked() {
                        sess.pdf_zoom = (sess.pdf_zoom - 0.1).clamp(0.5, 3.0);
                    }
                    if ui.button("＋").on_hover_text("放大 PDF（Ctrl+滚轮亦可）").clicked() {
                        sess.pdf_zoom = (sess.pdf_zoom + 0.1).clamp(0.5, 3.0);
                    }
                    ui.label(format!("缩放 {}%", (sess.pdf_zoom * 100.0).round() as i32));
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

    // 自动阅读推进（每帧驱动 + 请求重绘以保持动画/计时）。
    if auto_read.active {
        match sess.view_mode {
            ReaderViewMode::Paged => {
                if auto_read.tick_paged(auto_read_prefs) {
                    sess.next_page();
                    persist(store, sess);
                }
            }
            ReaderViewMode::Scroll => {
                let d = auto_read.tick_scroll(auto_read_prefs);
                sess.scroll_offset += d;
            }
        }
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
            let full_w = ui.available_width();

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
            } else if sess.view_mode == ReaderViewMode::Paged {
                let avail = ui.available_size();
                let text_h = (avail.y - bar_h(prefs) - 40.0).max(120.0);
                sess.ensure_measured(ctx, prefs, avail.x, text_h);
                render_paged(ui, prefs, sess, fg, full_w);
                if sess.format == BookFormat::Epub {
                    let range = sess.pages.get(sess.page_index).copied();
                    render_epub_images(ctx, ui, sess, prefs, range);
                }
            } else {
                render_scroll(ui, prefs, sess, fg);
            }

            // 底部信息栏。
            if prefs.show_bottom_info_bar {
                render_info_bar(ui, prefs, sess, false, fg, minimal_info);
            }
        });

    // 若设置面板改了阅读模式，通知外层持久化。
    if action == ReaderAction::None && sess.view_mode != view_mode_before {
        action = ReaderAction::ViewModeChanged;
    }

    // 排版变化由 ensure_measured 的 LayoutSig 自动触发重排并保持 offset；
    // prefs 变化由外层逐本持久化（见 mod.rs）。此处只需保证面板改动即时生效。
    action
}

fn default_fonts_root() -> std::path::PathBuf {
    // 与主数据目录保持一致：跨平台解析，不再依赖 $XDG_DATA_HOME / $HOME。
    youmeng_core::paths::resolve_data_root()
}

/// 分页模式正文渲染（含字距/行高；两端对齐以“撑满宽度”近似）。
fn render_paged(
    ui: &mut egui::Ui,
    prefs: &ReaderPreferences,
    sess: &ReaderSession,
    fg: egui::Color32,
    avail_w: f32,
) {
    let body = sess.current_page_text();
    let pad_x = prefs.padding_left.max(0.0);
    let pad_y = prefs.padding_top.max(0.0);
    let cfg = super::paging::PageConfig::from_prefs(
        prefs,
        avail_w,
        ui.available_height().max(120.0),
    );
    egui::Frame::none()
        .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
        .show(ui, |ui| {
            let mut job = LayoutJob::default();
            job.wrap.max_width = (avail_w - pad_x - prefs.padding_right.max(0.0)).max(40.0);
            let mut fmt = cfg.text_format(fg);
            if prefs.text_alignment == TextAlignment::Justify {
                // 近似：加大字距让行更“撑满”，不改变左对齐语义。
                fmt.extra_letter_spacing = (prefs.letter_spacing + 0.5).max(0.0);
            }
            job.append(&body, 0.0, fmt);
            ui.label(job);
        });
}

/// 滚动模式正文渲染（整本放在可滚动区内，autorea 驱动 `scroll_offset`）。
fn render_scroll(
    ui: &mut egui::Ui,
    prefs: &ReaderPreferences,
    sess: &mut ReaderSession,
    fg: egui::Color32,
) {
    let pad_x = prefs.padding_left.max(0.0);
    let pad_y = prefs.padding_top.max(0.0);
    let full_w = ui.available_width();
    let cfg = super::paging::PageConfig::from_prefs(prefs, full_w, 1000.0);
    let text = sess.text.clone();
    let offset = sess.scroll_offset;
    let out = egui::ScrollArea::vertical()
        .id_salt("reader_scroll")
        .vertical_scroll_offset(offset)
        .show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                .show(ui, |ui| {
                    let mut job = LayoutJob::default();
                    job.wrap.max_width = (full_w - pad_x - prefs.padding_right.max(0.0)).max(40.0);
                    job.append(&text, 0.0, cfg.text_format(fg));
                    ui.label(job);
                });
        });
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
            let render = {
                let doc = sess.pdf.as_ref().unwrap();
                crate::pdf::load_page_texture(ctx, doc, idx, scale, format!("pdf_page_{idx}"))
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

/// EPUB 插图：解码当前页范围内的图片并显示（按可用宽度缩放、仅缓存当前页纹理）。
fn render_epub_images(
    ctx: &Context,
    ui: &mut egui::Ui,
    sess: &mut ReaderSession,
    prefs: &ReaderPreferences,
    range: Option<(usize, usize)>,
) {
    if sess.epub_images.is_empty() {
        return;
    }
    let (s, e) = range.unwrap_or((0, usize::MAX));
    // 收集当前页要显示的图片（owned，避免与后面可变借用冲突）。
    let targets: Vec<(usize, Option<String>, String)> = sess
        .epub_images
        .iter()
        .enumerate()
        .filter(|(_, img)| img.text_offset >= s && img.text_offset < e.max(s + 1))
        .map(|(i, img)| (i, img.storage_path.clone(), img.alt.clone()))
        .collect();
    if targets.is_empty() {
        return;
    }
    // 驱逐当前页不再需要的纹理（内存控制）。
    let keep: std::collections::HashSet<String> = targets
        .iter()
        .filter_map(|(_, p, _)| p.clone())
        .collect();
    sess.image_textures.retain(|k, _| keep.contains(k));

    let max_w = (ui.available_width()
        - prefs.padding_left.max(0.0)
        - prefs.padding_right.max(0.0))
    .max(40.0);
    for (i, path, alt) in targets {
        match path {
            None => {
                ui.label(
                    egui::RichText::new(format!("[图片缺失: {alt}]"))
                        .italics()
                        .size(12.0),
                );
            }
            Some(path) => {
                if !sess.image_textures.contains_key(&path) {
                    match crate::image_util::load_image_texture(ctx, &path, format!("epub_img_{i}")) {
                        Ok((tex, _w, _h)) => {
                            sess.image_textures.insert(path.clone(), tex);
                        }
                        Err(err) => {
                            ui.label(
                                egui::RichText::new(format!("[图片解码失败: {alt} ({err})]"))
                                    .italics()
                                    .size(12.0),
                            );
                            continue;
                        }
                    }
                }
                if let Some(tex) = sess.image_textures.get(&path) {
                    let ts = tex.size_vec2();
                    let scale = (max_w / ts.x).min(1.0);
                    let disp = egui::vec2(ts.x * scale, ts.y * scale);
                    ui.add_space(6.0);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Image::new(egui::load::SizedTexture::new(tex.id(), disp)));
                    });
                    ui.add_space(6.0);
                }
            }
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
                sess.prev_page();
                persist(store, sess);
            }
            ReaderCommand::NextPage => {
                sess.next_page();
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
