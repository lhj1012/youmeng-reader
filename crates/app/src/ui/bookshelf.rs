//! 书架页：列出书籍（标题 + 作者 + 进度%），「导入书籍」按扩展名分流到 TXT / EPUB / PDF。
//! （编码检测→规范化→落盘→入库→章节持久化）。

use std::path::Path;

use egui::{pos2, vec2, Align, Align2, FontId, Layout, Rect, Sense, Stroke, Ui};
use youmeng_core::book::{Book, BookFormat};
use youmeng_core::store::Store;

use super::import_job::{ImportJob, ImportPayload, ImportStage};
use super::theme::{self, tokens, Palette};
use super::widgets;

/// 渲染书架页（嵌入到 shell 的 CentralPanel 中）；返回被点击打开的书籍 id。
///
/// 布局对齐 Flutter `library_page.dart` 的桌面 GridView：maxCrossAxisExtent 440、
/// mainAxisExtent 140、spacing 14、内边距 24/8/24/32、封面 72 宽 2:3。
pub fn show(
    ui: &mut Ui,
    store: &Store,
    books: &mut Vec<Book>,
    toast: &mut Option<String>,
    data_root: &Path,
    job: &mut ImportJob,
) -> Option<i64> {
    let p = theme::current_palette(ui.ctx());
    let mut open_id = None;

    // 拉取工作线程消息；完成 / 失败 / 取消都在这里收口（入库在 UI 线程）。
    job.poll();
    if let Some(payload) = job.take_finished() {
        finish_import(store, books, toast, payload);
    }
    if let Some(err) = job.error.take() {
        *toast = Some(err);
    }
    if job.cancelled {
        job.cancelled = false;
        *toast = Some("已取消导入".to_string());
    }

    // 顶部：标题 + 导入操作（Material 按钮）。
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("书架")
                .size(tokens::FONT_HEADLINE_SMALL)
                .strong()
                .color(p.on_surface),
        );
        ui.add_space(12.0);
        // 单按钮导入：按扩展名自动分流到 TXT / EPUB / PDF；导入期间禁用。
        let clicked = ui
            .add_enabled_ui(!job.running, |ui| {
                widgets::filled_button(ui, &p, "导入书籍").clicked()
            })
            .inner;
        if clicked {
            start_import(job, toast, data_root);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!("共 {} 本", books.len()))
                    .size(tokens::FONT_BODY_SMALL)
                    .color(p.on_surface_variant),
            );
        });
    });
    ui.add_space(8.0);
    widgets::divider(ui, &p);
    ui.add_space(8.0);

    if job.running {
        import_progress_panel(ui, &p, job);
        ui.ctx().request_repaint();
    }

    if books.is_empty() {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("书架为空，点击「导入书籍」添加第一本书。")
                    .size(tokens::FONT_BODY_MEDIUM)
                    .color(p.on_surface_variant),
            );
        });
        return None;
    }

    // 由可用宽度推算列数与卡片宽度（等价 Flutter GridView 的 maxCrossAxisExtent 440）。
    let avail = ui.available_width();
    let max_w = tokens::SHELF_MAX_WIDTH
        .min((avail - tokens::SHELF_PAD_L - tokens::SHELF_PAD_R).max(220.0));
    let spacing = tokens::SHELF_GRID_SPACING;
    let mut cols =
        ((max_w + spacing) / (tokens::SHELF_GRID_MAX_EXTENT + spacing)).floor() as usize;
    cols = cols.max(1);
    let card_w = ((max_w - spacing * (cols as f32 - 1.0)) / cols as f32).max(200.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        let mut idx = 0usize;
        while idx < books.len() {
            ui.horizontal(|ui| {
                for _ in 0..cols {
                    if idx >= books.len() {
                        break;
                    }
                    let b = &books[idx];
                    if book_card(ui, &p, b, card_w).clicked() {
                        open_id = Some(b.id);
                    }
                    idx += 1;
                }
            });
            ui.add_space(spacing);
        }
    });

    open_id
}

/// 单本书卡片：封面 72×(2:3) + 标题/作者/章节/进度，圆角/描边/间距按 token。
fn book_card(ui: &mut Ui, p: &Palette, b: &Book, width: f32) -> egui::Response {
    let height = tokens::SHELF_GRID_MAIN_EXTENT; // 140
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let bg = if resp.hovered() {
        p.surface_container_high
    } else {
        p.surface
    };
    ui.painter().rect(
        rect,
        egui::Rounding::same(tokens::RADIUS_MEDIUM),
        bg,
        Stroke::new(1.0_f32, p.outline_variant.gamma_multiply(0.55)),
    );

    let inner = rect.shrink(tokens::CARD_INNER_PAD); // Padding.all(12)
    let cover_w = tokens::COVER_WIDTH;
    let cover_h = (cover_w / tokens::COVER_ASPECT).min(inner.height());
    let cover_rect = Rect::from_min_size(
        pos2(inner.left(), inner.center().y - cover_h * 0.5),
        vec2(cover_w, cover_h),
    );
    draw_cover(ui.painter(), cover_rect, p, &b.title);

    let details = Rect::from_min_max(
        pos2(cover_rect.right() + tokens::COVER_DETAIL_GAP, inner.top()),
        pos2(inner.right(), inner.bottom()),
    );
    let mut d = ui.child_ui(details, Layout::top_down(Align::LEFT), None);
    d.spacing_mut().item_spacing = vec2(6.0, 4.0);

    // 来源徽标（labelSmall, radius 6, surfaceContainerHighest）。
    let online = b.source_path.as_deref().map(|s| s.starts_with("web-book-source:")).unwrap_or(false);
    let source_label = if online { "在线书源" } else { "本地书籍" };
    egui::Frame::none()
        .fill(p.surface_container_high)
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(egui::Margin {
            left: 7.0,
            right: 7.0,
            top: 2.0,
            bottom: 2.0,
        })
        .show(&mut d, |ui| {
            ui.label(
                egui::RichText::new(source_label)
                    .size(tokens::FONT_LABEL_SMALL)
                    .color(p.on_surface_variant),
            );
        });

    d.add(
        egui::Label::new(
            egui::RichText::new(&b.title)
                .size(tokens::FONT_TITLE_MEDIUM)
                .strong()
                .color(p.on_surface),
        )
        .truncate(),
    );

    let author = b.author.clone().unwrap_or_default();
    let author = if author.trim().is_empty() {
        "作者未知".to_string()
    } else {
        format!("作者：{}", author.trim())
    };
    d.add(
        egui::Label::new(
            egui::RichText::new(author)
                .size(tokens::FONT_BODY_MEDIUM)
                .color(p.on_surface_variant),
        )
        .truncate(),
    );

    let fmt = match b.format_kind() {
        BookFormat::Epub => "EPUB",
        BookFormat::Pdf => "PDF",
        BookFormat::Txt => "TXT",
    };
    d.add(
        egui::Label::new(
            egui::RichText::new(format!("{} · {} 字", fmt, b.total_chars))
                .size(tokens::FONT_BODY_SMALL)
                .color(p.on_surface_variant),
        )
        .truncate(),
    );

    let progress = if b.progress_percent <= 0.0 {
        "尚未开始阅读".to_string()
    } else {
        format!("阅读进度 {:.0}%", b.progress_percent)
    };
    d.add(
        egui::Label::new(
            egui::RichText::new(progress)
                .size(tokens::FONT_BODY_SMALL)
                .color(p.on_surface_variant),
        )
        .truncate(),
    );

    resp
}

/// 无图封面占位：按标题稳定哈希在 primary→secondary→tertiary 间取渐变色，
/// radiusSmall 圆角 + 轻微投影，居中显示首字（对齐 Flutter BookCoverPlaceholder）。
fn draw_cover(painter: &egui::Painter, rect: Rect, p: &Palette, title: &str) {
    let hash = stable_hash(title);
    let first = theme::blend_public(p.primary, p.secondary, (hash % 100) as f32 / 100.0);
    let second = theme::blend_public(
        p.secondary,
        p.tertiary,
        ((hash / 100) % 100) as f32 / 100.0,
    );
    // 投影（近似 boxShadow blur3 offset(1,2) black26）。
    painter.rect_filled(
        rect.translate(vec2(1.0, 2.0)),
        egui::Rounding::same(tokens::RADIUS_SMALL),
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 66),
    );
    // 底色 + 下半渐变（近似线性渐变）。
    painter.rect_filled(rect, egui::Rounding::same(tokens::RADIUS_SMALL), first);
    let bottom = Rect::from_min_max(pos2(rect.left(), rect.center().y), rect.max);
    painter.rect_filled(
        bottom.shrink2(vec2(1.0, 0.0)),
        egui::Rounding::same(tokens::RADIUS_SMALL - 2.0),
        second.gamma_multiply(0.55),
    );
    let ch = title.chars().next().map(|c| c.to_string()).unwrap_or_default();
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        ch,
        FontId::proportional(24.0),
        p.on_primary,
    );
}

/// 与 Flutter `_stableTextHash`（FNV-1a 变体）一致的稳定哈希。
fn stable_hash(value: &str) -> usize {
    let mut hash: u32 = 0x811c9dc5;
    for cu in value.encode_utf16() {
        hash ^= cu as u32;
        hash = hash.wrapping_mul(0x01000193) & 0x7fff_ffff;
    }
    hash as usize
}

/// 启动一次异步导入：文件选择必须在 UI 线程（rfd），其余全部丢给工作线程。
fn start_import(job: &mut ImportJob, toast: &mut Option<String>, data_root: &Path) {
    let picked = rfd::FileDialog::new()
        .add_filter("书籍", &["txt", "epub", "pdf"])
        .pick_file();
    let Some(path) = picked else {
        *toast = Some("已取消导入".to_string());
        return;
    };
    job.start(path, data_root.to_path_buf());
}

/// 工作线程交付的载荷 → **UI 线程**入库（rusqlite Connection 不跨线程）。
fn finish_import(
    store: &Store,
    books: &mut Vec<Book>,
    toast: &mut Option<String>,
    payload: ImportPayload,
) {
    match payload {
        ImportPayload::Txt {
            title,
            source,
            text,
            encoding,
            char_len,
            toc,
        } => match store.insert_book(None, &title, None, source.as_deref(), &text) {
            Ok(item_id) => {
                let _ = store.insert_toc_entries(item_id, &toc);
                *books = store.list_books().unwrap_or_default();
                *toast = Some(format!(
                    "已导入《{title}》 编码={encoding} · {char_len} 码元 · {} 章",
                    toc.len()
                ));
            }
            Err(e) => *toast = Some(format!("写入失败: {e}")),
        },
        ImportPayload::Epub {
            title,
            author,
            source,
            text,
            char_len,
            chapters,
            images,
            images_stored,
        } => match store.insert_book_with_format(
            None,
            &title,
            author.as_deref(),
            source.as_deref(),
            &text,
            BookFormat::Epub,
        ) {
            Ok(item_id) => {
                let _ = store.insert_toc_entries(item_id, &chapters);
                let _ = store.save_book_images(item_id, &images);
                *books = store.list_books().unwrap_or_default();
                *toast = Some(format!(
                    "已导入 EPUB《{title}》 {} 章 · {char_len} 码元 · {images_stored}/{} 图片落盘",
                    chapters.len(),
                    images.len()
                ));
            }
            Err(e) => *toast = Some(format!("写入失败: {e}")),
        },
        ImportPayload::Pdf {
            title,
            source_path,
            byte_length,
        } => match store.insert_pdf_book(None, &title, None, Some(source_path.as_str())) {
            Ok(_) => {
                *books = store.list_books().unwrap_or_default();
                *toast = Some(format!(
                    "已导入 PDF《{title}》 {byte_length} 字节 · 页数打开时读取"
                ));
            }
            Err(e) => *toast = Some(format!("写入失败: {e}")),
        },
    }
}

/// 导入进度面板：阶段中文名 + 进度条 + 取消。
fn import_progress_panel(ui: &mut Ui, p: &Palette, job: &mut ImportJob) {
    widgets::card(ui, p, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("正在导入：{}", job.source_name))
                    .size(tokens::FONT_BODY_MEDIUM)
                    .color(p.on_surface),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::outlined_button(ui, p, "取消").clicked() {
                    job.request_cancel();
                }
            });
        });
        ui.add_space(6.0);
        ui.add(
            egui::ProgressBar::new(job.progress.fraction.clamp(0.0, 1.0))
                .desired_width(ui.available_width())
                .text(job.progress.stage.label()),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(format!(
                "阶段 {}/{}",
                job.progress.stage.index() + 1,
                ImportStage::total()
            ))
            .size(tokens::FONT_BODY_SMALL)
            .color(p.on_surface_variant),
        );
    });
    ui.add_space(8.0);
}
