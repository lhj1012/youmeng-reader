//! egui 应用外壳：状态机（书架 / 阅读 / 设置）+ 阅读会话（真实字体测量分页 /
//! 进度恢复 / 目录）+ 阶段 2 的「45 设置项全接 UI + 逐本持久化 + 即时生效」。
//!
//! 关键点：
//! - `ReaderPreferences` 45 字段**每本书一行** JSON 存 `reader_preferences`；
//! - 应用主题 / 按键绑定 / AutoRead / 本书阅读模式存 `app_settings` KV；
//! - 任何设置改动立即落库并即时生效（排版类→重排保持 offset；外观类→重绘）。

pub mod app_settings_ui;
pub mod autorea;
pub mod bookshelf;
pub mod import_job;
pub mod paging;
pub mod reader;
pub mod settings_panel;
pub mod theme;
pub mod widgets;

#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod theme_tests;

use std::collections::HashMap;
use std::path::PathBuf;

use youmeng_core::book::{Book, BookFormat, BookImage};
use youmeng_core::import::toc_scan::{scan_chapters, TocEntry as ScannedTocEntry};
use youmeng_core::prefs_ext::{AutoReadPreferences, InputBindings, ReaderViewMode};
use youmeng_core::settings::ReaderPreferences;
use youmeng_core::store::Store;

use paging::PageConfig;
use settings_panel::SettingsTab;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Shelf,
    Me,
    Reader,
    Settings,
}

/// 「我的」页可触发的动作（在读 UI 时不直接改 self，返回后统一处理）。
enum MeAction {
    None,
    OpenShelf,
    OpenSettings(SettingsPageTab),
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
    u32,
    u32,
);

/// 由排版参数与尺寸构造布局签名（任一变化即触发重排）。
fn layout_sig(cfg: &PageConfig, width: f32, height: f32, alignment: u32) -> LayoutSig {
    (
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
        cfg.letter_spacing.to_bits(),
        alignment,
    )
}

/// 一次阅读会话：持有全文、UTF-16 码元缓存、章节目录、当前测量分页与页码。
pub struct ReaderSession {
    pub book_id: i64,
    pub title: String,
    pub text: String,
    pub units: Vec<u16>,
    /// 测量分页的 UTF-16 区间 `(start, end)`（首帧渲染时填充）。
    pub pages: Vec<(usize, usize)>,
    /// 与 `pages` 一一对应的页元素序列（文本行 + 图片块，图片块行内混排）。
    pub page_layouts: Vec<paging::PageLayout>,
    pub page_index: usize,
    /// 章节目录（来自 `scan_chapters`）。
    pub toc: Vec<ScannedTocEntry>,
    /// 各章节起始 UTF-16 偏移（供分页强制章节另起一页）。
    pub chapter_starts: Vec<usize>,
    pub show_settings: bool,
    pub show_toc: bool,
    pub show_bookmarks: bool,
    pub show_search: bool,
    pub show_controls: bool,
    /// 最近一次用户交互时刻：**仅在自动阅读进行中**用于 2.5 秒后隐藏 chrome
    /// （对齐 xaocen `readerAutomationHideAfter = 2500ms`）；正常阅读永不自动隐藏。
    pub last_interaction: std::time::Instant,
    pub search_query: String,
    pub search_hits: Vec<youmeng_core::search::SearchHit>,
    pub settings_tab: SettingsTab,
    /// 本书自动阅读驱动方式（连续滚动 / 定时翻页）——**只影响自动阅读**，
    /// 正文本身始终可滚动，翻页键只是「跳到相邻页边界」的快捷操作。
    pub view_mode: ReaderViewMode,
    /// 正文纵向滚动偏移（像素）——滚动是常态，ScrollArea 的真实 offset 每帧回写到这里。
    pub scroll_offset: f32,
    /// 待注入 ScrollArea 的一次性滚动目标（翻页 / 跳转 / 自动阅读推进用）。
    pub pending_scroll: Option<f32>,
    /// 滚动内容顶部内边距（像素），用于 offset ↔ 元素坐标换算。
    pub scroll_pad_top: f32,
    /// 上次把滚动进度写回数据库的时刻（自动阅读连续滚动时节流用）。
    pub last_persist: std::time::Instant,
    /// 上一帧自动阅读是否在推进（用于检测「刚启动 / 刚停止」）。
    pub prev_auto_active: bool,
    /// chrome 当前是否是被自动阅读计时隐藏的（区别于用户手动隐藏）。
    pub auto_hidden: bool,
    last_layout: Option<LayoutSig>,
    /// 打开时待恢复的进度偏移（首个测量分页完成后消费）。
    pending_restore: Option<usize>,
    /// 已应用字体（避免每帧重复 set_fonts）。
    applied_font: Option<String>,
    /// 书籍格式（决定阅读页走文本重排还是 PDF 光栅化）。
    pub format: BookFormat,
    /// PDF 总页数（非 PDF 书为 0）。
    pub pdf_page_count: usize,
    /// PDF 手动缩放倍率（叠加在「面板宽/页宽」推导出的基础 scale 上，默认 1.0）。
    pub pdf_zoom: f32,
    /// 已打开 PDF 文档（`pdf` feature 时才有；按页惰性渲染）。
    #[cfg(feature = "pdf")]
    pub pdf: Option<crate::pdf::PdfDoc>,
    /// PDF 纹理缓存：key = `(page_index, scale_bits)`；只保留当前页，切页驱逐。
    #[cfg(feature = "pdf")]
    pub pdf_textures: HashMap<(usize, u32), egui::TextureHandle>,
    /// EPUB 插图清单（正文偏移 + 落盘路径 + alt）。
    pub epub_images: Vec<BookImage>,
    /// EPUB 插图纹理缓存：key = storage_path；只保留当前页用到的图。
    pub image_textures: HashMap<String, egui::TextureHandle>,
    /// 滚动模式整本的扁平元素序列（行内混排；懒加载视口附近图片）。
    pub scroll_elements: Vec<paging::PageElement>,
    /// 滚动模式布局签名（prefs/宽度变化即重建）。
    scroll_sig: Option<LayoutSig>,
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
            show_controls: true,
            last_interaction: std::time::Instant::now(),
            search_query: String::new(),
            search_hits: Vec::new(),
            settings_tab: SettingsTab::Layout,
            view_mode: ReaderViewMode::Paged,
            scroll_offset: 0.0,
            pending_scroll: None,
            scroll_pad_top: 0.0,
            last_persist: std::time::Instant::now(),
            prev_auto_active: false,
            auto_hidden: false,
            last_layout: None,
            pending_restore: if restore_locator > 0 {
                Some(restore_locator)
            } else {
                None
            },
            applied_font: None,
            format: BookFormat::Txt,
            pdf_page_count: 0,
            pdf_zoom: 1.0,
            #[cfg(feature = "pdf")]
            pdf: None,
            #[cfg(feature = "pdf")]
            pdf_textures: HashMap::new(),
            epub_images: Vec::new(),
            image_textures: HashMap::new(),
            page_layouts: Vec::new(),
            scroll_elements: Vec::new(),
            scroll_sig: None,
        }
    }

    /// 构造一个 PDF 阅读会话（`pdf` feature 下可用）。`restore_page` 为 0 基页索引。
    #[cfg(feature = "pdf")]
    pub fn new_pdf(
        book_id: i64,
        title: String,
        doc: crate::pdf::PdfDoc,
        restore_page: usize,
    ) -> Self {
        let page_count = doc.page_count();
        let page_index = if page_count == 0 {
            0
        } else {
            restore_page.min(page_count - 1)
        };
        Self {
            book_id,
            title,
            text: String::new(),
            units: Vec::new(),
            pages: Vec::new(),
            page_index,
            toc: Vec::new(),
            chapter_starts: Vec::new(),
            show_settings: false,
            show_toc: false,
            show_bookmarks: false,
            show_search: false,
            show_controls: true,
            last_interaction: std::time::Instant::now(),
            search_query: String::new(),
            search_hits: Vec::new(),
            settings_tab: SettingsTab::Layout,
            view_mode: ReaderViewMode::Paged,
            scroll_offset: 0.0,
            pending_scroll: None,
            scroll_pad_top: 0.0,
            last_persist: std::time::Instant::now(),
            prev_auto_active: false,
            auto_hidden: false,
            last_layout: None,
            pending_restore: None,
            applied_font: None,
            format: BookFormat::Pdf,
            pdf_page_count: page_count,
            pdf_zoom: 1.0,
            pdf: Some(doc),
            pdf_textures: HashMap::new(),
            epub_images: Vec::new(),
            image_textures: HashMap::new(),
            page_layouts: Vec::new(),
            scroll_elements: Vec::new(),
            scroll_sig: None,
        }
    }

    pub fn total_units(&self) -> usize {
        self.units.len()
    }

    pub fn page_count(&self) -> usize {
        if self.format.is_pdf() {
            self.pdf_page_count
        } else {
            self.pages.len()
        }
    }

    pub fn current_locator(&self) -> usize {
        if self.format.is_pdf() {
            // PDF 复用 `locator` 字段存 0 基页索引。
            self.page_index
        } else if !self.scroll_elements.is_empty() {
            // 正文统一可滚动：当前位置由滚动偏移换算（与 ScrollArea 真实 offset 同步）。
            self.locator_for_scroll_y(self.scroll_offset)
        } else if let Some(&(s, _)) = self.pages.get(self.page_index) {
            s
        } else {
            self.pending_restore.unwrap_or(0)
        }
    }

    /// 滚动内容偏移 `y`（像素，含顶部内边距）→ 全文 UTF-16 偏移。
    pub fn locator_for_scroll_y(&self, y: f32) -> usize {
        let mut acc = self.scroll_pad_top;
        let mut last = 0usize;
        for e in &self.scroll_elements {
            let h = e.height();
            if y < acc + h {
                return match e {
                    paging::PageElement::TextRow { start, .. } => *start,
                    paging::PageElement::ImageBlock { .. } => last,
                };
            }
            acc += h;
            if let paging::PageElement::TextRow { start, .. } = e {
                last = *start;
            }
        }
        last
    }

    /// 全文 UTF-16 偏移 → 滚动内容偏移（像素）。取首个 `start >= locator` 的文本行顶边。
    pub fn scroll_y_for_locator(&self, locator: usize) -> f32 {
        let mut acc = self.scroll_pad_top;
        for e in &self.scroll_elements {
            if let paging::PageElement::TextRow { start, .. } = e {
                if *start >= locator {
                    return acc;
                }
            }
            acc += e.height();
        }
        acc
    }

    /// 滚动内容总高度（像素）。
    pub fn scroll_content_height(&self) -> f32 {
        self.scroll_elements.iter().map(|e| e.height()).sum::<f32>() + self.scroll_pad_top
    }

    /// 翻页（滚动是常态）：跳到相邻「页边界」对应的滚动偏移。
    /// 页边界来自 `ensure_measured` 的分页结果；返回是否真的移动了。
    pub fn page_jump_scroll(&mut self, forward: bool) -> bool {
        if self.pages.is_empty() {
            return false;
        }
        let cur = self.current_locator();
        let idx = paging::page_index_for_locator(&self.pages, cur);
        let target_idx = if forward {
            if idx + 1 >= self.pages.len() {
                return false;
            }
            idx + 1
        } else {
            if idx == 0 {
                return false;
            }
            idx - 1
        };
        let loc = self.pages[target_idx].0;
        self.pending_scroll = Some(self.scroll_y_for_locator(loc));
        self.page_index = target_idx;
        true
    }

    /// 跳转到指定 UTF-16 偏移：PDF 走页索引，文本走滚动偏移。
    pub fn jump_to_locator(&mut self, locator: usize) {
        self.goto_locator(locator);
        if !self.format.is_pdf() {
            self.pending_scroll = Some(self.scroll_y_for_locator(locator));
        }
    }

    pub fn progress_percent(&self) -> f64 {
        if self.format.is_pdf() {
            if self.pdf_page_count == 0 {
                return 0.0;
            }
            ((self.page_index + 1) as f64 / self.pdf_page_count as f64 * 100.0).clamp(0.0, 100.0)
        } else {
            let total = self.units.len();
            if total == 0 {
                0.0
            } else {
                (self.current_locator().min(total) as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
            }
        }
    }

    pub fn current_page_text(&self) -> String {
        if let Some(&(s, e)) = self.pages.get(self.page_index) {
            let e = e.min(self.units.len());
            let s = s.min(e);
            // 图片占位符 `\u{FFFC}` 不在正文里显示（插图在文本下方单独渲染）。
            String::from_utf16_lossy(&self.units[s..e]).replace('\u{FFFC}', "")
        } else {
            String::new()
        }
    }

    /// 用真实字体测量重排版（GUI 每帧按可用尺寸调用；尺寸/排版参数不变则跳过）。
    ///
    /// 重排后保持「当前阅读位置 `offset` 不变」：旧位置由 `self.current_locator()`
    /// 给出，重排后定位回该偏移所在页。任何 A 类排版参数变化都会改变 `LayoutSig`
    /// 从而触发重排。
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
        let al = match prefs.text_alignment {
            youmeng_core::settings::TextAlignment::Left => 0u32,
            youmeng_core::settings::TextAlignment::Justify => 1u32,
        };
        let sig = layout_sig(&cfg, width, height, al);
        if self.last_layout == Some(sig) {
            return;
        }
        let old = if self.pages.is_empty() {
            self.pending_restore.unwrap_or(0)
        } else {
            self.current_locator()
        };
        let specs = self.build_image_specs();
        self.page_layouts =
            paging::paginate_measured_blocks(ctx, &self.text, &cfg, &self.chapter_starts, &specs);
        self.pages = self
            .page_layouts
            .iter()
            .map(|p| (p.start, p.end))
            .collect();
        let target = self.pending_restore.take().unwrap_or(old);
        self.page_index = paging::page_index_for_locator(&self.pages, target);
        self.last_layout = Some(sig);
    }

    /// 抽取每张插图的排版输入（图片索引 + 正文偏移 + 原始像素尺寸）。
    /// 像素尺寸只读文件头（`image_dimensions`），不解码整图，内存开销可忽略。
    fn build_image_specs(&self) -> Vec<paging::ImageSpec> {
        let total = self.units.len();
        self.epub_images
            .iter()
            .enumerate()
            .map(|(i, img)| {
                let px = img
                    .storage_path
                    .as_ref()
                    .and_then(|p| image::image_dimensions(p).ok());
                paging::ImageSpec {
                    index: i,
                    text_offset: img.text_offset.min(total),
                    px,
                }
            })
            .collect()
    }

    /// 滚动模式布局：整本扁平元素序列（行内混排），按签名缓存，prefs/宽度变化才重建。
    pub fn ensure_scroll_layout(
        &mut self,
        ctx: &egui::Context,
        prefs: &ReaderPreferences,
        width: f32,
    ) {
        if width <= 4.0 {
            return;
        }
        let cfg = PageConfig::from_prefs(prefs, width, 1000.0);
        let al = match prefs.text_alignment {
            youmeng_core::settings::TextAlignment::Left => 0u32,
            youmeng_core::settings::TextAlignment::Justify => 1u32,
        };
        let sig = layout_sig(&cfg, width, 1000.0, al);
        if self.scroll_sig == Some(sig) && !self.scroll_elements.is_empty() {
            return;
        }
        let specs = self.build_image_specs();
        self.scroll_elements =
            paging::layout_all(ctx, &self.text, &cfg, &self.chapter_starts, &specs);
        self.scroll_sig = Some(sig);
    }

    /// 取走「打开书籍时待恢复的进度」（一次性）。
    pub fn take_pending_restore(&mut self) -> Option<usize> {
        self.pending_restore.take()
    }

    /// 把待恢复进度换算成一次性滚动目标（需在 `ensure_scroll_layout` 之后调用）。
    pub fn restore_locator(&mut self, locator: usize) {
        if self.scroll_elements.is_empty() {
            self.pending_restore = Some(locator);
            return;
        }
        self.page_index = paging::page_index_for_locator(&self.pages, locator);
        self.pending_scroll = Some(self.scroll_y_for_locator(locator));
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
        if self.format.is_pdf() {
            if self.page_index + 1 < self.pdf_page_count {
                self.page_index += 1;
            }
        } else if self.page_index + 1 < self.pages.len() {
            self.page_index += 1;
        }
    }

    pub fn prev_page(&mut self) {
        if self.page_index > 0 {
            self.page_index -= 1;
        }
    }
}

/// 「设置」页的 Tab（应用主题 / 按键绑定 / AutoRead）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsPageTab {
    Theme,
    KeyBindings,
    AutoRead,
}

pub struct YoumengApp {
    pub store: Store,
    pub prefs: ReaderPreferences,
    pub screen: Screen,
    pub shelf_books: Vec<Book>,
    pub reader: Option<ReaderSession>,
    pub toast: Option<String>,
    pub db_path: PathBuf,
    pub data_root: PathBuf,
    /// 已扫描到的用户字体（`<data_root>/fonts/*.ttf|otf`）。
    pub available_fonts: Vec<String>,
    // ---- 应用级设置（app_settings KV） ----
    pub app_theme: youmeng_core::settings::ThemeMode,
    pub input_bindings: InputBindings,
    pub auto_read_prefs: AutoReadPreferences,
    pub auto_read: autorea::AutoRead,
    /// 正在录制按键的命令。
    pub recording_command: Option<youmeng_core::prefs_ext::ReaderCommand>,
    pub settings_page_tab: SettingsPageTab,
    /// 第一帧是否已写日志（`GUI: first frame rendered` + GL 版本），只写一次。
    first_frame_logged: bool,
    /// 异步导入任务（书架页持有；工作线程 + 进度面板）。
    pub import_job: import_job::ImportJob,
}

impl YoumengApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_cjk_fonts(&cc.egui_ctx);
        // 视觉负载：关闭抗锯齿羽化（feathering），并把羽化半径压到 0，
        // 降低每帧镶嵌（tessellation）开销，纯色 UI 下视觉差异极小。
        // 注：egui 0.29 / epaint 的 TessellationOptions 无 dithering 字段（版本差异）。
        cc.egui_ctx.tessellation_options_mut(|t| {
            t.feathering = false;
            t.feathering_size_in_pixels = 0.0;
        });

        let data_root = default_data_root();
        let db_path = data_root.join("library.db");
        let store = match Store::open(&db_path) {
            Ok(s) => s,
            Err(e) => {
                crate::diag::log_line(&format!(
                    "SETUP: 打开数据库 {db_path:?} 失败: {e}；回退到内存库"
                ));
                match Store::open_in_memory() {
                    Ok(s) => s,
                    Err(e2) => {
                        // 内存库也失败（极端场景，如运行时不可用 / OOM）：再退一步到临时目录磁盘库。
                        // 仍失败则记录并以退出码 1 优雅收尾——绝不 `expect` panic：
                        // Windows GUI 子系统下 panic 只会闪退、无任何可见信息。
                        crate::diag::log_line(&format!(
                            "SETUP: 内存库初始化失败: {e2}；尝试临时目录磁盘库"
                        ));
                        let fallback = std::env::temp_dir().join("youmeng-reader-fallback.db");
                        match Store::open(&fallback) {
                            Ok(s) => s,
                            Err(e3) => {
                                crate::diag::log_line(&format!(
                                    "FATAL: 所有数据库后端均不可用: {e3}；无法启动"
                                ));
                                std::process::exit(1);
                            }
                        }
                    }
                }
            }
        };
        // 全局偏好（item_id=0）作为新书的默认模板。
        let prefs = store.load_preferences().unwrap_or_default();
        let shelf_books = store.list_books().unwrap_or_default();
        let available_fonts = theme::user_font_files(&data_root);

        // 应用级设置。
        let app_theme = store.load_app_theme().unwrap_or_default();
        let input_bindings = store.load_input_bindings().unwrap_or_default();
        let auto_read_prefs = store.load_auto_read().unwrap_or_default();
        theme::apply_app_theme(&cc.egui_ctx, app_theme);

        Self {
            store,
            prefs,
            screen: Screen::Shelf,
            shelf_books,
            reader: None,
            toast: None,
            db_path,
            data_root,
            available_fonts,
            app_theme,
            input_bindings,
            auto_read_prefs,
            auto_read: autorea::AutoRead::new(),
            recording_command: None,
            settings_page_tab: SettingsPageTab::Theme,
            first_frame_logged: false,
            import_job: import_job::ImportJob::new(),
        }
    }

    /// 保存当前偏好：若在阅读中则逐本存，否则存全局模板（item_id=0）。
    fn persist_prefs(&self) {
        match self.reader.as_ref() {
            Some(sess) => {
                let _ = self.store.save_book_preferences(sess.book_id, &self.prefs);
            }
            None => {
                let _ = self.store.save_preferences(&self.prefs);
            }
        }
    }

    fn open_book(&mut self, id: i64) {
        let Some(book) = self.shelf_books.iter().find(|b| b.id == id).cloned() else {
            self.toast = Some(format!("书 #{id} 不在书架中"));
            return;
        };
        let format = book.format_kind();

        // 本书偏好：有则用，无则回退全局模板（并写入本书）。
        let prefs = match self.store.load_book_preferences(id) {
            Ok(Some(p)) => p,
            _ => {
                let base = self.prefs.clone();
                let _ = self.store.save_book_preferences(id, &base);
                base
            }
        };
        self.prefs = prefs;

        let restore = self
            .store
            .get_progress(id)
            .ok()
            .flatten()
            .map(|(loc, _)| loc)
            .unwrap_or(0);
        let view_mode = self.store.load_view_mode(id).unwrap_or_default();
        if format.is_pdf() {
            #[cfg(feature = "pdf")]
            {
                let src = match book.source_path.clone() {
                    Some(s) => s,
                    None => {
                        self.toast = Some("该 PDF 缺少源文件路径".to_string());
                        return;
                    }
                };
                match crate::pdf::PdfDoc::open(&src) {
                    Ok(doc) => {
                        let title = book.title.clone();
                        let sess = ReaderSession::new_pdf(id, title.clone(), doc, restore);
                        self.toast = Some(format!("已打开 PDF《{title}》"));
                        self.reader = Some(sess);
                        self.screen = Screen::Reader;
                    }
                    Err(e) => self.toast = Some(format!("打开 PDF 失败: {e}")),
                }
            }
            #[cfg(not(feature = "pdf"))]
            {
                let _ = restore;
                self.toast = Some("当前构建未启用 PDF 支持（--no-default-features）".to_string());
            }
            return;
        }

        // 文本类（TXT / EPUB）
        match self.store.get_book_text(id) {
            Ok(Some(text)) => {
                let title = book.title.clone();
                let mut sess = ReaderSession::new(id, title.clone(), text, restore);
                sess.format = format;
                sess.view_mode = view_mode;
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
                // EPUB 插图清单（落盘资产）随会话加载。
                if format == BookFormat::Epub {
                    sess.epub_images = self.store.load_book_images(id).unwrap_or_default();
                }
                self.toast = Some(format!("已打开《{title}》"));
                self.reader = Some(sess);
                self.screen = Screen::Reader;
            }
            other => {
                let msg = match other {
                    Ok(None) | Ok(Some(_)) => "该书没有正文记录".to_string(),
                    Err(e) => format!("读取失败: {e}"),
                };
                self.toast = Some(msg);
            }
        }
    }

    /// 把当前偏好写回全局模板（离开阅读后保持“上次设置”作为新书默认）。
    fn snapshot_global_template(&mut self) {
        let _ = self.store.save_preferences(&self.prefs);
    }
}

fn default_data_root() -> PathBuf {
    // 跨平台数据目录：dirs::data_dir()/YoumengReader → <exe>/data → temp/YoumengReader。
    // 绝不硬编码 Linux 专属路径（$XDG_DATA_HOME / /root / ~/.local / /tmp）。
    youmeng_core::paths::resolve_data_root()
}

impl eframe::App for YoumengApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // 逐帧 / 阶段日志：默认关闭（见下方 verbose 判断），仅在 debug 构建或
        // YOUMENG_DIAG=1 时按「前 5 帧 + 每 30 帧」采样。崩溃时最后一条 stage 日志
        // 即「崩在第几帧、哪个绘制阶段」；正常退出由 `eframe exited normally (frames=N)` 收尾。
        let frame_no = crate::diag::bump_frame();
        // 逐帧 / 阶段日志默认关闭：每帧写文件是持续的同步 I/O，是明显的卡顿来源。
        // 仅在 debug 构建，或显式设置环境变量 YOUMENG_DIAG=1 时，按「前 5 帧 + 每 30 帧」
        // 采样开启。发布版（release 且未设 YOUMENG_DIAG）不写逐帧日志；
        // 启动日志、panic、首帧、错误日志不受此开关影响。
        let diag_enabled = cfg!(debug_assertions)
            || std::env::var("YOUMENG_DIAG").ok().as_deref() == Some("1");
        let verbose = diag_enabled && (frame_no <= 5 || frame_no % 30 == 0);
        if verbose {
            crate::diag::log_line(&format!("frame {frame_no} update begin"));
        }

        // 第一帧诊断：窗口真的被创建并渲染出首帧 + 打印实际 OpenGL 版本 / 渲染器。
        // 只在第一次 update 写一次；拿不到 GL 上下文则写 unavailable 后跳过。
        if !self.first_frame_logged {
            self.first_frame_logged = true;
            crate::diag::log_line("GUI: first frame rendered — window is up");
            match frame.gl() {
                Some(gl) => {
                    use eframe::glow::HasContext;
                    // get_parameter_string 是 unsafe trait 方法；此刻 GL 上下文在 update 内是当前的。
                    let version = unsafe { gl.get_parameter_string(eframe::glow::VERSION) };
                    let renderer = unsafe { gl.get_parameter_string(eframe::glow::RENDERER) };
                    crate::diag::log_line(&format!(
                        "GL: version={version} renderer={renderer}"
                    ));
                }
                None => {
                    crate::diag::log_line("GL: version probe unavailable");
                }
            }
        }

        // 应用主题即时生效（切换后下一帧即重绘）。
        theme::apply_app_theme(ctx, self.app_theme);

        // 全局 toast（底部细条，仅有提示时显示，可点「知道了」清除）。
        if let Some(t) = self.toast.clone() {
            let p = theme::current_palette(ctx);
            let mut clear = false;
            egui::TopBottomPanel::bottom("toast_bar")
                .frame(egui::Frame::none().fill(p.surface_container).inner_margin(egui::Margin {
                    left: 16.0,
                    right: 16.0,
                    top: 6.0,
                    bottom: 6.0,
                }))
                .show(ctx, |ui| {
                    let p = theme::current_palette(ui.ctx());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(t.clone())
                                .size(theme::tokens::FONT_BODY_SMALL)
                                .color(p.on_surface_variant),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::outlined_button(ui, &p, "知道了").clicked() {
                                clear = true;
                            }
                        });
                    });
                });
            if clear {
                self.toast = None;
            }
        }

        match self.screen {
            Screen::Shelf | Screen::Me => {
                self.show_shell(ctx);
                if verbose {
                    crate::diag::log_line(&format!("frame {frame_no} shell drawn"));
                }
            }
            Screen::Settings => {
                self.show_settings_screen(ctx);
                if verbose {
                    crate::diag::log_line(&format!("frame {frame_no} settings drawn"));
                }
            }
            Screen::Reader => {
                let mut go_back = false;
                let prefs_before = self.prefs.clone();
                if let Some(sess) = self.reader.as_mut() {
                    let action = reader::show(
                        ctx,
                        &self.store,
                        &mut self.prefs,
                        sess,
                        &mut self.toast,
                        &self.available_fonts,
                        &self.auto_read_prefs,
                        &mut self.auto_read,
                        &self.input_bindings,
                    );
                    if verbose {
                        crate::diag::log_line(&format!("frame {frame_no} reader drawn"));
                    }
                    match action {
                        reader::ReaderAction::Back => {
                            let id = sess.book_id;
                            let loc = sess.current_locator();
                            let pct = sess.progress_percent();
                            let _ = self.store.update_progress(id, loc, pct);
                            go_back = true;
                        }
                        reader::ReaderAction::ViewModeChanged => {
                            let id = sess.book_id;
                            let mode = sess.view_mode;
                            let _ = self.store.save_view_mode(id, mode);
                        }
                        reader::ReaderAction::None => {}
                    }
                } else {
                    go_back = true;
                }
                // 设置变化立即持久化（逐本）。
                if self.prefs != prefs_before {
                    self.persist_prefs();
                }
                if go_back {
                    self.snapshot_global_template();
                    self.reader = None;
                    self.screen = Screen::Shelf;
                    self.shelf_books = self.store.list_books().unwrap_or_default();
                }
            }
        }

        if verbose {
            crate::diag::log_line(&format!("frame {frame_no} update end"));
        }
    }
}

impl YoumengApp {
    /// 一级外壳：桌面（≥720）用左侧栏，窄屏用底部导航条；内容为书架或「我的」。
    fn show_shell(&mut self, ctx: &egui::Context) {
        let is_desktop = ctx.screen_rect().width() >= theme::tokens::DESKTOP_BREAKPOINT;
        let p = theme::current_palette(ctx);
        let current = self.screen;
        let mut nav_to: Option<Screen> = None;

        if is_desktop {
            egui::SidePanel::left("shell_sidebar")
                .frame(egui::Frame::none().fill(p.surface_container).inner_margin(egui::Margin {
                    left: 12.0,
                    right: 12.0,
                    top: 16.0,
                    bottom: 16.0,
                }))
                .exact_width(theme::tokens::SIDEBAR_WIDTH)
                .resizable(false)
                .show(ctx, |ui| {
                    let p = theme::current_palette(ui.ctx());
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("◈").size(26.0).color(p.primary));
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Youmeng Reader")
                                .size(theme::tokens::FONT_TITLE_SMALL)
                                .strong()
                                .color(p.on_surface),
                        );
                    });
                    ui.add_space(20.0);
                    if widgets::sidebar_item(ui, &p, "📚", "书架", current == Screen::Shelf).clicked() {
                        nav_to = Some(Screen::Shelf);
                    }
                    ui.add_space(4.0);
                    if widgets::sidebar_item(ui, &p, "👤", "我的", current == Screen::Me).clicked() {
                        nav_to = Some(Screen::Me);
                    }
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("本地阅读")
                                .size(theme::tokens::FONT_BODY_SMALL)
                                .color(p.on_surface_variant),
                        );
                    });
                });
        } else {
            egui::TopBottomPanel::bottom("shell_bottom_nav")
                .frame(egui::Frame::none().fill(p.surface).inner_margin(egui::Margin {
                    left: 8.0,
                    right: 8.0,
                    top: 4.0,
                    bottom: 4.0,
                }))
                .show(ctx, |ui| {
                    let p = theme::current_palette(ui.ctx());
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 8.0) / 2.0;
                        if shell_bottom_item(ui, &p, w, "📚", "书架", current == Screen::Shelf) {
                            nav_to = Some(Screen::Shelf);
                        }
                        if shell_bottom_item(ui, &p, w, "👤", "我的", current == Screen::Me) {
                            nav_to = Some(Screen::Me);
                        }
                    });
                });
        }

        let pad = if is_desktop { 24.0 } else { 16.0 };
        let books_len = self.shelf_books.len();
        let mut opened: Option<i64> = None;
        let mut me_action = MeAction::None;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.background).inner_margin(egui::Margin {
                left: pad,
                right: pad,
                top: pad,
                bottom: pad,
            }))
            .show(ctx, |ui| {
                match current {
                    Screen::Shelf => {
                        opened = bookshelf::show(
                            ui,
                            &self.store,
                            &mut self.shelf_books,
                            &mut self.toast,
                            &self.data_root,
                            &mut self.import_job,
                        );
                    }
                    Screen::Me => {
                        let p = theme::current_palette(ui.ctx());
                        me_action = me_surface(ui, &p, books_len);
                    }
                    _ => {}
                }
            });

        if let Some(s) = nav_to {
            self.screen = s;
        }
        match me_action {
            MeAction::OpenShelf => self.screen = Screen::Shelf,
            MeAction::OpenSettings(tab) => {
                self.settings_page_tab = tab;
                self.screen = Screen::Settings;
            }
            MeAction::None => {}
        }
        if let Some(id) = opened {
            self.open_book(id);
        }
    }

    fn show_settings_screen(&mut self, ctx: &egui::Context) {
        let p = theme::current_palette(ctx);
        let mut back = false;
        let mut new_tab = self.settings_page_tab;
        egui::TopBottomPanel::top("settings_top")
            .frame(egui::Frame::none().fill(p.surface).inner_margin(egui::Margin {
                left: 12.0,
                right: 12.0,
                top: 8.0,
                bottom: 8.0,
            }))
            .show(ctx, |ui| {
                let p = theme::current_palette(ui.ctx());
                ui.horizontal(|ui| {
                    if widgets::chrome_icon_button(ui, &p, "←", false).clicked() {
                        back = true;
                    }
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("阅读设置")
                            .size(theme::tokens::FONT_TITLE_MEDIUM)
                            .strong()
                            .color(p.on_surface),
                    );
                });
                ui.add_space(8.0);
                let labels = ["应用主题", "按键绑定", "AutoRead"];
                let mut idx = match new_tab {
                    SettingsPageTab::Theme => 0,
                    SettingsPageTab::KeyBindings => 1,
                    SettingsPageTab::AutoRead => 2,
                };
                if widgets::segmented(ui, &p, &labels, &mut idx) {
                    new_tab = match idx {
                        1 => SettingsPageTab::KeyBindings,
                        2 => SettingsPageTab::AutoRead,
                        _ => SettingsPageTab::Theme,
                    };
                }
            });
        self.settings_page_tab = new_tab;
        if back {
            self.screen = Screen::Me;
            return;
        }

        let mut theme_changed = false;
        let mut bindings_changed = false;
        let mut auto_read_changed = false;
        let tab = self.settings_page_tab;
        let pad = 20.0;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.background).inner_margin(egui::Margin {
                left: pad,
                right: pad,
                top: pad,
                bottom: pad,
            }))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match tab {
                    SettingsPageTab::Theme => {
                        theme_changed = app_settings_ui::app_theme_page(ui, &mut self.app_theme);
                    }
                    SettingsPageTab::KeyBindings => {
                        bindings_changed = app_settings_ui::keybinding_page(
                            ui,
                            ctx,
                            &mut self.input_bindings,
                            &mut self.recording_command,
                        );
                    }
                    SettingsPageTab::AutoRead => {
                        auto_read_changed =
                            app_settings_ui::autoread_page(ui, &mut self.auto_read_prefs);
                    }
                });
            });

        if theme_changed {
            let _ = self.store.save_app_theme(self.app_theme);
        }
        if bindings_changed {
            let _ = self.store.save_input_bindings(&self.input_bindings);
        }
        if auto_read_changed {
            let _ = self.store.save_auto_read(&self.auto_read_prefs);
        }
    }
}

/// 一级底部导航单项（宽 w、高 62 的图标+label 按钮）。
fn shell_bottom_item(
    ui: &mut egui::Ui,
    p: &theme::Palette,
    w: f32,
    icon: &str,
    label: &str,
    selected: bool,
) -> bool {
    ui.allocate_ui(egui::vec2(w, theme::tokens::READER_BOTTOM_ITEM_HEIGHT), |ui| {
        ui.set_width(w);
        widgets::bottom_nav_item(ui, p, icon, label, selected).clicked()
    })
    .inner
}

/// 「我的」页：Section label + Card 内 ListTile（图标 + 标题 + 副标题 + 右箭头）。
fn me_surface(ui: &mut egui::Ui, p: &theme::Palette, books_count: usize) -> MeAction {
    let mut action = MeAction::None;
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new("个人阅读信息与应用设置")
            .size(theme::tokens::FONT_BODY_MEDIUM)
            .color(p.on_surface_variant),
    );
    ui.add_space(20.0);

    widgets::section_label(ui, p, "阅读信息");
    if widgets::list_tile(
        ui,
        p,
        "📚",
        "本地书库",
        &format!("管理已导入的电子书（当前 {books_count} 本）"),
        true,
    )
    .clicked()
    {
        action = MeAction::OpenShelf;
    }

    ui.add_space(20.0);
    widgets::section_label(ui, p, "应用设置");
    if widgets::list_tile(ui, p, "🎨", "应用主题", "浅色 / 深色 / 跟随系统", true).clicked() {
        action = MeAction::OpenSettings(SettingsPageTab::Theme);
    }
    ui.add_space(12.0);
    if widgets::list_tile(ui, p, "⌨", "按键与操作", "自定义翻页、章节与阅读控制快捷键", true)
        .clicked()
    {
        action = MeAction::OpenSettings(SettingsPageTab::KeyBindings);
    }
    ui.add_space(12.0);
    if widgets::list_tile(ui, p, "⏩", "自动阅读", "滚动速度与分页翻页间隔", true).clicked() {
        action = MeAction::OpenSettings(SettingsPageTab::AutoRead);
    }

    ui.add_space(20.0);
    ui.label(
        egui::RichText::new("每本书的字号、间距、边距和主题可在 Reader 中通过 Aa 调整。")
            .size(theme::tokens::FONT_BODY_SMALL)
            .color(p.on_surface_variant),
    );
    action
}
