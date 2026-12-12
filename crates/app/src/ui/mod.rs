//! egui 应用外壳：状态机（书架 / 阅读）+ 阅读会话（真实字体测量分页 / 进度恢复 / 目录）。

pub mod bookshelf;
pub mod paging;
pub mod reader;
pub mod settings_panel;
pub mod theme;

use std::path::PathBuf;

use xaocen_core::book::Book;
use xaocen_core::import::toc_scan::{scan_chapters, TocEntry as ScannedTocEntry};
use xaocen_core::settings::ReaderPreferences;
use xaocen_core::store::Store;

use paging::PageConfig;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Shelf,
    Reader,
}

/// 布局签名：宽度/高度 + 影响分页的排版参数，任一变化即重排。
type LayoutSig = (
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
);

/// 一次阅读会话：持有全文、UTF-16 码元缓存、章节目录、当前测量分页与页码。
pub struct ReaderSession {
    pub book_id: i64,
    pub title: String,
    pub text: String,
    pub units: Vec<u16>,
    /// 测量分页的 UTF-16 区间 `(start, end)`（首帧渲染时填充）。
    pub pages: Vec<(usize, usize)>,
    pub page_index: usize,
    /// 章节目录（来自 `scan_chapters`）。
    pub toc: Vec<ScannedTocEntry>,
    /// 各章节起始 UTF-16 偏移（供分页强制章节另起一页）。
    pub chapter_starts: Vec<usize>,
    pub show_settings: bool,
    pub show_toc: bool,
    pub show_bookmarks: bool,
    pub show_search: bool,
    pub search_query: String,
    pub search_hits: Vec<xaocen_core::search::SearchHit>,
    last_layout: Option<LayoutSig>,
    /// 打开时待恢复的进度偏移（首个测量分页完成后消费）。
    pending_restore: Option<usize>,
}

impl ReaderSession {
    pub fn new(book_id: i64, title: String, text: String, restore_locator: usize) -> Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        let toc = scan_chapters(&text);
        let chapter_starts = toc.iter().map(|e| e.start_char_offset).collect();
        Self {
            book_id,
            title,
            text,
            units,
            pages: Vec::new(),
            page_index: 0,
            toc,
            chapter_starts,
            show_settings: false,
            show_toc: false,
            show_bookmarks: false,
            show_search: false,
            search_query: String::new(),
            search_hits: Vec::new(),
            last_layout: None,
            pending_restore: if restore_locator > 0 {
                Some(restore_locator)
            } else {
                None
            },
        }
    }

    pub fn total_units(&self) -> usize {
        self.units.len()
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn current_locator(&self) -> usize {
        if let Some(&(s, _)) = self.pages.get(self.page_index) {
            s
        } else {
            self.pending_restore.unwrap_or(0)
        }
    }

    pub fn progress_percent(&self) -> f64 {
        let total = self.units.len();
        if total == 0 {
            0.0
        } else {
            (self.current_locator().min(total) as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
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

    /// 用真实字体测量重排版（GUI 每帧按可用尺寸调用；尺寸/排版参数不变则跳过）。
    pub fn ensure_measured(
        &mut self,
        ctx: &egui::Context,
        prefs: &ReaderPreferences,
        width: f32,
        height: f32,
    ) {
        if width <= 4.0 || height <= 4.0 {
            return;
        }
        let cfg = PageConfig::from_prefs(prefs, width, height);
        let sig: LayoutSig = (
            width.to_bits(),
            height.to_bits(),
            cfg.font_size.to_bits(),
            cfg.line_height.to_bits(),
            cfg.paragraph_spacing.to_bits(),
            cfg.first_line_indent.to_bits(),
            cfg.padding_left.to_bits(),
            cfg.padding_right.to_bits(),
            cfg.padding_top.to_bits(),
            cfg.padding_bottom.to_bits(),
        );
        if self.last_layout == Some(sig) {
            return;
        }
        let old = if self.pages.is_empty() {
            self.pending_restore.unwrap_or(0)
        } else {
            self.current_locator()
        };
        self.pages = paging::paginate_measured(ctx, &self.text, &cfg, &self.chapter_starts);
        let target = self.pending_restore.take().unwrap_or(old);
        self.page_index = paging::page_index_for_locator(&self.pages, target);
        self.last_layout = Some(sig);
    }

    /// 跳转到指定 UTF-16 偏移所在页。
    pub fn goto_locator(&mut self, locator: usize) {
        if self.pages.is_empty() {
            self.pending_restore = Some(locator);
            return;
        }
        self.page_index = paging::page_index_for_locator(&self.pages, locator);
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
    pub data_root: PathBuf,
}

impl XaocenApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_cjk_fonts(&cc.egui_ctx);

        let data_root = default_data_root();
        let db_path = data_root.join("library.db");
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
            data_root,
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
                // 读取历史进度并恢复到该偏移所在页。
                let restore = self
                    .store
                    .get_progress(id)
                    .ok()
                    .flatten()
                    .map(|(loc, _)| loc)
                    .unwrap_or(0);
                let mut sess = ReaderSession::new(id, title.clone(), text, restore);
                // 若已持久化目录（例如 EPUB 的 nav/NCX），优先使用它覆盖 TXT 正则扫描结果。
                if let Ok(entries) = self.store.list_toc_entries(id) {
                    if !entries.is_empty() {
                        let toc: Vec<ScannedTocEntry> = entries
                            .into_iter()
                            .map(|(title, level, loc)| ScannedTocEntry {
                                title,
                                start_char_offset: loc.max(0) as usize,
                                level,
                            })
                            .collect();
                        sess.chapter_starts = toc.iter().map(|e| e.start_char_offset).collect();
                        sess.toc = toc;
                    }
                }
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

fn default_data_root() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("xaocen-rs");
    let _ = std::fs::create_dir_all(&dir);
    dir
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
                if let Some(id) = bookshelf::show(
                    ctx,
                    &self.store,
                    &mut self.shelf_books,
                    &mut self.toast,
                    &self.data_root,
                ) {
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
