//! 书架页：列出书籍（标题 + 作者 + 进度%），「导入 TXT」用 rfd 选文件。

use egui::Context;
use xaocen_core::book::Book;
use xaocen_core::store::Store;

/// 渲染书架页；返回被点击打开的书籍 id。
pub fn show(
    ctx: &Context,
    store: &Store,
    books: &mut Vec<Book>,
    toast: &mut Option<String>,
) -> Option<i64> {
    let mut open_id = None;

    egui::TopBottomPanel::top("shelf_toolbar").show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.heading("书架");
            ui.separator();
            if ui.button("导入 TXT").clicked() {
                import_txt(store, books, toast);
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

fn import_txt(store: &Store, books: &mut Vec<Book>, toast: &mut Option<String>) {
    let picked = rfd::FileDialog::new()
        .add_filter("文本文件", &["txt", "TXT"])
        .pick_file();
    let Some(path) = picked else {
        *toast = Some("已取消导入".to_string());
        return;
    };
    match std::fs::read_to_string(&path) {
        Ok(content) => {
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("未命名")
                .to_string();
            match store.insert_book(None, &title, None, path.to_str(), &content) {
                Ok(_id) => {
                    *books = store.list_books().unwrap_or_default();
                    *toast = Some(format!(
                        "已导入《{}》（{} 字符）",
                        title,
                        content.chars().count()
                    ));
                }
                Err(e) => *toast = Some(format!("写入失败: {e}")),
            }
        }
        Err(e) => *toast = Some(format!("读取失败: {e}")),
    }
}
