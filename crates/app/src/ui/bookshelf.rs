//! 书架页：列出书籍（标题 + 作者 + 进度%），「导入 TXT」走完整导入链路
//! （编码检测→规范化→落盘→入库→章节持久化）。

use std::path::Path;

use egui::Context;
use youmeng_core::book::{Book, BookFormat, BookImage};
use youmeng_core::store::Store;

/// 渲染书架页；返回被点击打开的书籍 id。
pub fn show(
    ctx: &Context,
    store: &Store,
    books: &mut Vec<Book>,
    toast: &mut Option<String>,
    data_root: &Path,
) -> Option<i64> {
    let mut open_id = None;

    egui::TopBottomPanel::top("shelf_toolbar").show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.heading("书架");
            ui.separator();
            if ui.button("导入 TXT").clicked() {
                import_txt(store, books, toast, data_root);
            }
            if ui.button("导入 EPUB").clicked() {
                import_epub(store, books, toast, data_root);
            }
            if ui.button("导入 PDF").clicked() {
                import_pdf(store, books, toast, data_root);
            }
            if ui.button("新建书单").clicked() {
                match store.insert_collection("未命名书单", 0) {
                    Ok(_) => *toast = Some("已新建书单".to_string()),
                    Err(e) => *toast = Some(format!("新建书单失败: {e}")),
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!("共 {} 本", books.len()));
            });
        });
    });

    egui::CentralPanel::default().show(ctx, |ui| {
        if books.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label("书架为空，点击「导入 TXT」添加第一本书。");
            });
            return;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for b in books.iter() {
                let text = book_row_text(b);
                let resp = ui.add(
                    egui::Button::new(egui::RichText::new(text).size(15.0))
                        .min_size(egui::vec2(ui.available_width(), 48.0)),
                );
                if resp.clicked() {
                    open_id = Some(b.id);
                }
                ui.add_space(4.0);
            }
        });
    });

    open_id
}

fn book_row_text(b: &Book) -> String {
    let author = b.author.clone().unwrap_or_else(|| "未知作者".to_string());
    format!("{}   ·   {}    —    {:.1}%", b.title, author, b.progress_percent)
}

fn import_txt(store: &Store, books: &mut Vec<Book>, toast: &mut Option<String>, data_root: &Path) {
    let picked = rfd::FileDialog::new()
        .add_filter("文本文件", &["txt", "TXT"])
        .pick_file();
    let Some(path) = picked else {
        *toast = Some("已取消导入".to_string());
        return;
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            *toast = Some(format!("读取失败: {e}"));
            return;
        }
    };
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unnamed.txt");

    let imp = match youmeng_core::import::import_txt_bytes(&bytes, file_name, data_root) {
        Ok(v) => v,
        Err(e) => {
            *toast = Some(format!("导入失败: {e}"));
            return;
        }
    };

    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("未命名")
        .to_string();

    match store.insert_book(None, &title, None, path.to_str(), &imp.normalized_text) {
        Ok(item_id) => {
            // 章节扫描并持久化到 toc_entries。
            let toc = youmeng_core::import::scan_chapters(&imp.normalized_text);
            let entries: Vec<(String, i64, i64)> = toc
                .iter()
                .map(|e| (e.title.clone(), e.level, e.start_char_offset as i64))
                .collect();
            let _ = store.insert_toc_entries(item_id, &entries);
            *books = store.list_books().unwrap_or_default();
            *toast = Some(format!(
                "已导入《{}》 编码={} · {} 码元 · {} 章",
                title,
                imp.detected_encoding,
                imp.normalized_character_length,
                toc.len()
            ));
        }
        Err(e) => *toast = Some(format!("写入失败: {e}")),
    }
}

fn import_epub(store: &Store, books: &mut Vec<Book>, toast: &mut Option<String>, data_root: &Path) {
    let picked = rfd::FileDialog::new()
        .add_filter("EPUB 电子书", &["epub", "EPUB"])
        .pick_file();
    let Some(path) = picked else {
        *toast = Some("已取消导入".to_string());
        return;
    };
    let imp = match youmeng_core::import::import_epub_file(&path, data_root) {
        Ok(v) => v,
        Err(e) => {
            *toast = Some(format!("EPUB 导入失败: {e}"));
            return;
        }
    };
    match store.insert_book_with_format(
        None,
        &imp.title,
        imp.author.as_deref(),
        path.to_str(),
        &imp.normalized_text,
        BookFormat::Epub,
    ) {
        Ok(item_id) => {
            let entries: Vec<(String, i64, i64)> = imp
                .chapters
                .iter()
                .map(|c| (c.title.clone(), c.level, c.start_char_offset as i64))
                .collect();
            let _ = store.insert_toc_entries(item_id, &entries);
            // 插图资产清单（落盘路径 + 正文偏移 + alt）持久化，供阅读页按页加载。
            let images: Vec<BookImage> = imp
                .images
                .iter()
                .map(|i| BookImage {
                    text_offset: i.text_offset,
                    storage_path: i.storage_path.clone(),
                    alt: i.src.clone(),
                })
                .collect();
            let stored = images
                .iter()
                .filter(|i| i.storage_path.is_some())
                .count();
            let _ = store.save_book_images(item_id, &images);
            *books = store.list_books().unwrap_or_default();
            *toast = Some(format!(
                "已导入 EPUB《{}》 {} 章 · {} 码元 · {}/{} 图片落盘",
                imp.title,
                imp.chapters.len(),
                imp.normalized_character_length,
                stored,
                imp.images.len()
            ));
        }
        Err(e) => *toast = Some(format!("写入失败: {e}")),
    }
}

#[cfg(feature = "pdf")]
fn import_pdf(store: &Store, books: &mut Vec<Book>, toast: &mut Option<String>, data_root: &Path) {
    let picked = rfd::FileDialog::new()
        .add_filter("PDF 文档", &["pdf", "PDF"])
        .pick_file();
    let Some(path) = picked else {
        *toast = Some("已取消导入".to_string());
        return;
    };
    let imp = match youmeng_core::import::import_pdf_file(&path, data_root) {
        Ok(v) => v,
        Err(e) => {
            *toast = Some(format!("PDF 导入失败: {e}"));
            return;
        }
    };
    // 记录复制落盘后的 source.pdf 路径（原文件移动/删除后仍可阅读）。
    match store.insert_pdf_book(None, &imp.title, None, Some(imp.source_path.as_str())) {
        Ok(_) => {
            *books = store.list_books().unwrap_or_default();
            *toast = Some(format!(
                "已导入 PDF《{}》 {} 字节 · 页数打开时读取",
                imp.title, imp.byte_length
            ));
        }
        Err(e) => *toast = Some(format!("写入失败: {e}")),
    }
}

#[cfg(not(feature = "pdf"))]
fn import_pdf(_store: &Store, _books: &mut Vec<Book>, toast: &mut Option<String>, _data_root: &Path) {
    *toast = Some("当前构建未启用 PDF 支持".to_string());
}
