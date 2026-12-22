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
    delete_candidate: &mut Option<(i64, String)>,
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

    // 顶部对齐 xaocen `library_page.dart`：Column(crossAxisAlignment.start)
    // → 标题「本地书库」headlineSmall → 12 → 「导入书籍」FilledButton（带 add 图标）
    // → Divider → 居中 maxWidth 1120 的 GridView(24,8,24,32)。
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new("本地书库")
            .size(tokens::FONT_HEADLINE_SMALL)
            .color(p.on_surface),
    );
    ui.add_space(12.0);
    if job.running {
        // 导入中：按钮替换为进度面板（与 xaocen `_ImportProgressPanel` 一致的位置）。
        import_progress_panel(ui, &p, job);
        // 进度面板按 ~30fps 轮询即可：旧实现每帧 request_repaint（不限帧率），
        // 软件渲染下会在导入期间把 CPU 全部吃满、反过来拖慢导入与交互。
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    } else if widgets::filled_button(ui, &p, "＋ 导入书籍").clicked() {
        // 单按钮导入：按扩展名自动分流到 TXT / EPUB / PDF。
        start_import(job, toast, data_root);
    }
    ui.add_space(16.0);
    widgets::divider(ui, &p);
    ui.add_space(4.0);

    if books.is_empty() {
        // 对齐 xaocen `_LibraryEmptyState`: Padding(24) 内 titleMedium + bodyMedium。
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("书架还是空的")
                    .size(tokens::FONT_TITLE_MEDIUM)
                    .strong()
                    .color(p.on_surface),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("书库为空，点击“导入书籍”开始")
                    .size(tokens::FONT_BODY_MEDIUM)
                    .color(p.on_surface_variant),
            );
        });
        return None;
    }

    // GridView.builder(maxCrossAxisExtent: 440, mainAxisExtent: 140,
    //   crossAxisSpacing/mainAxisSpacing: 14, padding: 24/8/24/32, maxWidth: 1120)
    // Flutter 的 SliverGridDelegateWithMaxCrossAxisExtent 列数 = ceil(width / (440 + spacing))。
    let avail = ui.available_width();
    let max_w = tokens::SHELF_MAX_WIDTH.min(avail);
    let spacing = tokens::SHELF_GRID_SPACING;
    let cols = ((max_w / (tokens::SHELF_GRID_MAX_EXTENT + spacing)).ceil() as usize).max(1);
    let card_w = ((max_w - spacing * (cols as f32 - 1.0)) / cols as f32).max(120.0);
    let x0 = ui.max_rect().left() + ((avail - max_w) * 0.5).max(0.0);
    let y0 = ui.cursor().top() + 4.0;
    let h0 = (ui.max_rect().bottom() - y0 - 8.0).max(80.0);
    let grid_rect = Rect::from_min_size(pos2(x0 + tokens::SHELF_PAD_L * 0.0, y0), vec2(max_w, h0));
    let mut grid = ui.child_ui(grid_rect, Layout::top_down(Align::LEFT), None);
    let mut confirm_delete = false;
    let mut cancel_delete = false;
    grid.spacing_mut().item_spacing.x = spacing;
    grid.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().show(&mut grid, |ui| {
        let mut idx = 0usize;
        while idx < books.len() {
            ui.horizontal(|ui| {
                for _ in 0..cols {
                    if idx >= books.len() {
                        break;
                    }
                    let b = &books[idx];
                    let response = book_card(ui, &p, b, card_w);
                    if response.clicked() {
                        open_id = Some(b.id);
                    }
                    if response.secondary_clicked() {
                        *delete_candidate = Some((b.id, b.title.clone()));
                    }
                    idx += 1;
                }
            });
            ui.add_space(spacing);
        }
    });

    if let Some((id, title)) = delete_candidate.clone() {
        egui::Window::new("删除书籍")
            .id(egui::Id::new("shelf_delete_book_confirm"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.label(format!("确定从书架删除《{title}》吗？"));
                ui.add_space(6.0);
                ui.label("阅读进度、书签和本书设置也会删除；原始文件保留。");
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if widgets::filled_button(ui, &p, "确认删除").clicked() {
                        confirm_delete = true;
                    }
                    if widgets::outlined_button(ui, &p, "取消").clicked() {
                        cancel_delete = true;
                    }
                });
            });
        if confirm_delete {
            match store.delete_book(id) {
                Ok(()) => {
                    books.retain(|b| b.id != id);
                    *toast = Some("已从书架删除".to_string());
                }
                Err(e) => *toast = Some(format!("删除失败：{e}")),
            }
            *delete_candidate = None;
        } else if cancel_delete {
            *delete_candidate = None;
        }
    }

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
    // xaocen BookCoverPlaceholder: 首字 fontSize 12 / w700 / onPrimary，居中小字。
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        ch,
        FontId::proportional(12.0),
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
            encoding: _encoding,
            char_len: _char_len,
            toc,
        } => match store.insert_book(None, &title, None, source.as_deref(), &text) {
            Ok(item_id) => {
                let _ = store.insert_toc_entries(item_id, &toc);
                *books = store.list_books().unwrap_or_default();
                *toast = Some("导入成功".to_string());
            }
            Err(e) => *toast = Some(format!("写入失败: {e}")),
        },
        ImportPayload::Epub {
            title,
            author,
            source,
            text,
            char_len: _char_len,
            chapters,
            images,
            images_stored: _images_stored,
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
                *toast = Some("导入成功".to_string());
            }
            Err(e) => *toast = Some(format!("写入失败: {e}")),
        },
        ImportPayload::Pdf {
            title,
            source_path,
            byte_length: _byte_length,
        } => match store.insert_pdf_book(None, &title, None, Some(source_path.as_str())) {
            Ok(_) => {
                *books = store.list_books().unwrap_or_default();
                *toast = Some("导入成功".to_string());
            }
            Err(e) => *toast = Some(format!("写入失败: {e}")),
        },
    }
}

/// 导入进度面板：阶段中文名 + 进度条 + 取消。返回进度条矩形供响应式测试。
fn import_progress_panel(ui: &mut Ui, p: &Palette, job: &mut ImportJob) -> egui::Rect {
    let panel_w = ui.available_width();
    let mut bar_rect = egui::Rect::ZERO;
    widgets::card(ui, p, |ui| {
        // 固定为当前可用宽度，长文件名只截断，不把进度面板撑出窗口。
        ui.set_width(panel_w);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::outlined_button(ui, p, "取消").clicked() {
                    job.request_cancel();
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("正在导入：{}", job.source_name))
                            .size(tokens::FONT_BODY_MEDIUM)
                            .color(p.on_surface),
                    )
                    .truncate(),
                );
            });
        });
        ui.add_space(6.0);
        bar_rect = ui.add(
            egui::ProgressBar::new(job.progress.fraction.clamp(0.0, 1.0))
                .desired_width(ui.available_width())
                .text(job.progress.stage.label()),
        ).rect;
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
    bar_rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_progress_bar_shrinks_with_available_width() {
        let ctx = egui::Context::default();
        theme::install_cjk_fonts(&ctx);
        let mut job = ImportJob::new();
        job.running = true;
        job.source_name = "很长很长的书名-用于验证窗口缩小时进度条不会超出屏幕.txt".repeat(4);
        job.progress.fraction = 0.5;
        job.progress.stage = ImportStage::Decode;
        for width in [900.0_f32, 420.0, 240.0] {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 600.0),
                )),
                ..Default::default()
            };
            let mut measured = egui::Rect::ZERO;
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let p = theme::current_palette(ctx);
                    measured = import_progress_panel(ui, &p, &mut job);
                });
            });
            assert!(measured.width() > 0.0);
            assert!(measured.width() <= width, "进度条超出窗口：{width}");
        }
    }
}
