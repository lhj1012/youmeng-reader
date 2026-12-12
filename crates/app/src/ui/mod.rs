//! egui 应用外壳：状态机（书架 / 阅读）+ 阅读会话。

pub mod bookshelf;
pub mod reader;
pub mod settings_panel;
pub mod theme;

use std::path::PathBuf;

use xaocen_core::book::Book;
use xaocen_core::settings::ReaderPreferences;
use xaocen_core::store::Store;

use reader::estimate_chars_per_page;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Shelf,
    Reader,
}

/// 一次阅读会话：持有全文与 UTF-16 码元缓存、当前分页与页码。
pub struct ReaderSession {
    pub book_id: i64,
    pub title: String,
    pub text: String,
    pub units: Vec<u16>,
    pub pages: Vec<(usize, usize)>,
    pub page_index: usize,
    pub chars_per_page: usize,
    pub show_settings: bool,
}

impl ReaderSession {
    pub fn new(book_id: i64, title: String, text: String) -> Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        Self {
            book_id,
            title,
            text,
            units,
            pages: Vec::new(),
            page_index: 0,
            chars_per_page: 0,
            show_settings: false,
        }
    }

    pub fn total_units(&self) -> usize {
        self.units.len()
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn current_locator(&self) -> usize {
        self.pages.get(self.page_index).map(|(s, _)| *s).unwrap_or(0)
    }

    pub fn progress_percent(&self) -> f64 {
        let n = self.pages.len();
        if n == 0 {
            0.0
        } else {
            ((self.page_index + 1) as f64 / n as f64 * 100.0).min(100.0)
        }
    }

    pub fn current_page_text(&self) -> String {
        if let Some(&(s, e)) = self.pages.get(self.page_index) {
            let e = e.min(self.units.len());
            let s = s.min(e);
            String::from_utf16_lossy(&self.units[s..e])
        } else {
            String::new()
        }
    }

    /// 按新的每页容量重排，并尽量保持原来的相对阅读位置。
    pub fn rebuild(&mut self, chars_per_page: usize) {
        let total = self.units.len().max(1);
        let old_frac = if self.pages.is_empty() {
            0.0
        } else {
            self.pages
                .get(self.page_index)
                .map(|(s, _)| *s as f64 / total as f64)
                .unwrap_or(0.0)
        };
        self.chars_per_page = chars_per_page.max(1);
        self.pages = xaocen_core::paginate(&self.text, self.chars_per_page);
        if self.pages.is_empty() {
            self.page_index = 0;
            return;
        }
        let target = (old_frac * total as f64) as usize;
        let mut idx = 0;
        for (i, (s, _)) in self.pages.iter().enumerate() {
            if *s <= target {
                idx = i;
            } else {
                break;
            }
        }
        self.page_index = idx.min(self.pages.len() - 1);
    }

    /// 若可用尺寸导致每页容量变化，则重排。
    pub fn ensure_layout(&mut self, prefs: &ReaderPreferences, width: f32, height: f32) {
        let cpp = estimate_chars_per_page(prefs, width, height);
        if cpp != self.chars_per_page {
            self.rebuild(cpp);
        }
    }

    pub fn next_page(&mut self) {
        if self.page_index + 1 < self.pages.len() {
            self.page_index += 1;
        }
    }

    pub fn prev_page(&mut self) {
        if self.page_index > 0 {
            self.page_index -= 1;
        }
    }
}

pub struct XaocenApp {
    pub store: Store,
    pub prefs: ReaderPreferences,
    pub screen: Screen,
    pub shelf_books: Vec<Book>,
    pub reader: Option<ReaderSession>,
    pub toast: Option<String>,
    pub db_path: PathBuf,
}

impl XaocenApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_cjk_fonts(&cc.egui_ctx);

        let db_path = default_db_path();
        let store = match Store::open(&db_path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("warning: 打开数据库 {db_path:?} 失败: {e}；回退到内存库");
                Store::open_in_memory().expect("内存库初始化失败")
            }
        };
        let prefs = store.load_preferences().unwrap_or_default();
        let shelf_books = store.list_books().unwrap_or_default();

        Self {
            store,
            prefs,
            screen: Screen::Shelf,
            shelf_books,
            reader: None,
            toast: None,
            db_path,
        }
    }

    fn open_book(&mut self, id: i64) {
        match self.store.get_book_text(id) {
            Ok(Some(text)) => {
                let title = self
                    .shelf_books
                    .iter()
                    .find(|b| b.id == id)
                    .map(|b| b.title.clone())
                    .unwrap_or_else(|| format!("书 #{id}"));
                let mut sess = ReaderSession::new(id, title.clone(), text);
                // 首帧会按真实可用尺寸重排；这里先给一个初值避免空页。
                sess.rebuild(estimate_chars_per_page(&self.prefs, 800.0, 1000.0));
                self.toast = Some(format!("已打开《{title}》"));
                self.reader = Some(sess);
                self.screen = Screen::Reader;
            }
            other => {
                let msg = match other {
                    Ok(None) => "该书没有正文记录".to_string(),
                    Err(e) => format!("读取失败: {e}"),
                    _ => unreachable!(),
                };
                self.toast = Some(msg);
            }
        }
    }
}

fn default_db_path() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("xaocen-rs");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("library.db")
}

impl eframe::App for XaocenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 全局提示条
        egui::TopBottomPanel::top("global_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("XAOCEN Reader").strong());
                ui.separator();
                if let Some(t) = &self.toast {
                    ui.label(t);
                }
            });
        });

        match self.screen {
            Screen::Shelf => {
                if let Some(id) =
                    bookshelf::show(ctx, &self.store, &mut self.shelf_books, &mut self.toast)
                {
                    self.open_book(id);
                }
            }
            Screen::Reader => {
                let mut go_back = false;
                if let Some(sess) = self.reader.as_mut() {
                    let action = reader::show(
                        ctx,
                        &self.store,
                        &mut self.prefs,
                        sess,
                        &mut self.toast,
                    );
                    if action == reader::ReaderAction::Back {
                        let id = sess.book_id;
                        let loc = sess.current_locator();
                        let pct = sess.progress_percent();
                        let _ = self.store.update_progress(id, loc, pct);
                        go_back = true;
                    }
                } else {
                    go_back = true;
                }
                if go_back {
                    self.reader = None;
                    self.screen = Screen::Shelf;
                    self.shelf_books = self.store.list_books().unwrap_or_default();
                }
            }
        }
    }
}
