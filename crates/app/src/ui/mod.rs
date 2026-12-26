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
pub mod layout_cache;
pub mod paging;
pub mod reader;
pub mod settings_panel;
pub mod theme;
pub mod widgets;

#[cfg(test)]
mod layout_flow_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod theme_tests;

use std::collections::HashMap;
use std::path::PathBuf;

use youmeng_core::book::{Book, BookFormat, BookImage};
use youmeng_core::import::toc_scan::{scan_chapters, TocEntry as ScannedTocEntry};
use youmeng_core::prefs_ext::{
    AutoReadPreferences, BossKeyAction, BossKeyPrefs, InputBindings, ReaderViewMode,
};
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
type LayoutSig = [u32; 13];

/// 缓存根目录（`<data_root>/cache`），只解析一次。
pub(crate) fn cache_root() -> PathBuf {
    use std::sync::OnceLock;
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| youmeng_core::paths::resolve_data_root().join("cache"))
        .clone()
}

fn font_layout_key(prefs: &ReaderPreferences) -> u32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    prefs.font_id.hash(&mut h);
    h.finish() as u32
}

/// 由排版参数与尺寸构造布局签名（任一变化即触发重排）。
fn layout_sig(cfg: &PageConfig, width: f32, height: f32, alignment: u32, font_key: u32) -> LayoutSig {
    [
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
        font_key,
    ]
}

/// 一次阅读会话：持有全文、UTF-16 码元缓存、章节目录、当前测量分页与页码。
pub struct ReaderSession {
    pub book_id: i64,
    pub title: String,
    /// Canonical text buffer (UTF-16 code units). The old duplicate UTF-8 `text` field
    /// was removed: it cost ~11 MB for the 3.8M-char novel and was only read by layout/search.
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
    /// 下次打开目录时，将虚拟化列表滚动到当前章节。
    pub toc_scroll_pending: bool,
    /// 字体选择在 Aa 设置卡片内展开（不使用会被遮住的浮动下拉框）。
    pub font_chooser_open: bool,
    /// 弹层代数：每次打开弹层 +1，Area Id 拼接它，避免复用上一次的状态
    /// 导致第二次打开设置等弹层时点击失效。
    pub modal_epoch: u32,
    /// 底部「自动」打开 xaocen 式自动阅读中心（自动阅读 / 自动阅读设置）。
    pub show_auto_hub: bool,
    /// 自动阅读设置底部弹层（速度 / 翻页间隔 + 开始/暂停/继续/停止）。
    pub show_auto_settings: bool,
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
    /// 上次持久化时的 locator（位置没变就不重复写库，避免空闲拖动时反复 fsync）。
    last_persisted_locator: usize,
    /// 上一帧自动阅读是否在推进（用于检测「刚启动 / 刚停止」）。
    pub prev_auto_active: bool,
    /// chrome 当前是否是被自动阅读计时隐藏的（区别于用户手动隐藏）。
    pub auto_hidden: bool,
    last_layout: Option<LayoutSig>,
    /// 打开时待恢复的进度偏移（首个测量分页完成后消费）。
    pending_restore: Option<usize>,
    /// 「应当显示的阅读位置」。渐进排版期间 `pending_restore` 每帧被阅读页取走又补回，
    /// 这里单独留一份，用于判断「已排好的部分是否覆盖当前阅读位置」（预览安装条件）。
    restore_target: usize,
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
    /// `scroll_elements` 每行的顶边 y（内容坐标，不含 padding；长度 == 元素数）。
    /// 供渲染虚拟化与 locator ↔ y 换算二分查找（O(log n)）。
    pub scroll_tops: Vec<f32>,
    /// 全部滚动元素高度之和（不含 padding）。
    pub scroll_total_h: f32,
    /// 滚动模式布局签名（prefs/宽度变化即重建）。
    scroll_sig: Option<LayoutSig>,
    /// 已应用排版参数（字体/字号/行距/字距/边距）。窗口缩放或设置拖动期间新签名会先
    /// 等 160ms 稳定再重排，这期间继续用旧参数渲染，避免半成品重排导致卡顿/错位。
    pub scroll_cfg: Option<PageConfig>,
    /// 已应用排版的内容可用宽度（与 `scroll_cfg`/`scroll_elements` 配套）。
    pub scroll_usable_w: f32,
    /// 待重排签名 + 截止时刻（防抖）。
    pending_layout: Option<(LayoutSig, LayoutSig, std::time::Instant)>,
    /// 渐进式（时间片）整书重排：宽高变化稳定后不一次性同步重排（大书 1s），
    /// 而是每帧做一小块，界面保持响应。完成后安装新布局。
    progressive: Option<ProgressiveLayoutJob>,
    /// UTF-8 正文快照（懒建一次，供渐进式重排的每片共用；避免每次重排都
    /// `String::from_utf16_lossy` 一个 11MB 字符串）。
    text_utf8_cache: Option<std::sync::Arc<String>>,
}

/// 一次渐进式整书重排的任务状态。
struct ProgressiveLayoutJob {
    builder: paging::ProgressiveFlat,
    flat_sig: LayoutSig,
    page_sig: LayoutSig,
    cfg_flat: PageConfig,
    /// 重排前当前阅读位置（完成后回到同一 locator 所在行）。
    old_locator: usize,
    /// 可用高度（分页用）。
    usable_height: f32,
    /// 是否已经做过「预览安装」（把已排好的部分先显示出来）。
    preview_installed: bool,
    /// 磁盘缓存 key（完成安装后据此落盘）。
    cache_key: u64,
}

impl ReaderSession {
    /// 常规构造：扫描 TXT 章节目录。
    pub fn new(book_id: i64, title: String, text: String, restore_locator: usize) -> Self {
        let mut sess = Self::new_without_scan(book_id, title, text, restore_locator);
        let toc = scan_chapters(&sess.text_utf8());
        sess.chapter_starts = toc.iter().map(|e| e.start_char_offset).collect();
        sess.toc = toc;
        sess
    }

    /// 跳过正则扫描的构造：EPUB 等已持久化目录的书用它，避免打开时重复扫描
    /// 数百万字（打开卡顿的主要来源之一）。
    pub fn new_without_scan(
        book_id: i64,
        title: String,
        text: String,
        restore_locator: usize,
    ) -> Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        Self {
            book_id,
            title,
            units,
            pages: Vec::new(),
            page_index: 0,
            toc: Vec::new(),
            chapter_starts: Vec::new(),
            show_settings: false,
            show_toc: false,
            show_bookmarks: false,
            show_search: false,
            toc_scroll_pending: false,
            font_chooser_open: false,
            modal_epoch: 0,
            show_auto_hub: false,
            show_auto_settings: false,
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
            last_persisted_locator: 0,
            prev_auto_active: false,
            auto_hidden: false,
            last_layout: None,
            pending_restore: if restore_locator > 0 {
                Some(restore_locator)
            } else {
                None
            },
            restore_target: restore_locator,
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
            scroll_elements: Vec::new(),
            scroll_tops: Vec::new(),
            scroll_total_h: 0.0,
            scroll_sig: None,
            scroll_cfg: None,
            scroll_usable_w: 0.0,
            pending_layout: None,
            progressive: None,
            text_utf8_cache: None,
        }
    }

    /// Reconstruct UTF-8 text only for operations that require it (book search / relayout).
    /// This is transient: the long-lived session keeps just the UTF-16 buffer.
    pub fn text_utf8(&self) -> String {
        String::from_utf16_lossy(&self.units)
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
            units: Vec::new(),
            pages: Vec::new(),
            page_index,
            toc: Vec::new(),
            chapter_starts: Vec::new(),
            show_settings: false,
            show_toc: false,
            show_bookmarks: false,
            show_search: false,
            toc_scroll_pending: false,
            font_chooser_open: false,
            modal_epoch: 0,
            show_auto_hub: false,
            show_auto_settings: false,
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
            last_persisted_locator: 0,
            prev_auto_active: false,
            auto_hidden: false,
            last_layout: None,
            pending_restore: None,
            restore_target: 0,
            applied_font: None,
            format: BookFormat::Pdf,
            pdf_page_count: page_count,
            pdf_zoom: 1.0,
            pdf: Some(doc),
            pdf_textures: HashMap::new(),
            epub_images: Vec::new(),
            image_textures: HashMap::new(),
            scroll_elements: Vec::new(),
            scroll_tops: Vec::new(),
            scroll_total_h: 0.0,
            scroll_sig: None,
            scroll_cfg: None,
            scroll_usable_w: 0.0,
            pending_layout: None,
            progressive: None,
            text_utf8_cache: None,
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
        let n = self.scroll_elements.len();
        if n == 0 {
            return 0;
        }
        // 热路径：每帧顶栏 / 进度 / 章节信息都会问「当前位置」。用缓存的
        // row tops 做二分查找，O(log n) 取代 O(n)（十万行级书差距明显）。
        if self.scroll_tops.len() == n {
            let target = y - self.scroll_pad_top;
            let mut idx = self
                .scroll_tops
                .partition_point(|&t| t <= target)
                .saturating_sub(1);
            if idx >= n {
                idx = n - 1;
            }
            return match &self.scroll_elements[idx] {
                paging::PageElement::TextRow { start, .. } => *start,
                paging::PageElement::ImageBlock { .. } => {
                    // 与旧线性实现一致：图片块位置返回它之前最近的文本行起点。
                    for e in self.scroll_elements[..idx].iter().rev() {
                        if let paging::PageElement::TextRow { start, .. } = e {
                            return *start;
                        }
                    }
                    0
                }
            };
        }
        // 兼容手工构造 scroll_elements 的测试 / 兜底路径。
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
        if self.scroll_tops.len() == self.scroll_elements.len() {
            for (i, e) in self.scroll_elements.iter().enumerate() {
                if let paging::PageElement::TextRow { start, .. } = e {
                    if *start >= locator {
                        return self.scroll_pad_top + self.scroll_tops[i];
                    }
                }
            }
            return self.scroll_pad_top + self.scroll_total_h;
        }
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
        if self.scroll_tops.len() == self.scroll_elements.len() {
            self.scroll_pad_top + self.scroll_total_h
        } else {
            self.scroll_elements.iter().map(|e| e.height()).sum::<f32>() + self.scroll_pad_top
        }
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

    /// 用真实字体测量排版（GUI 每帧按可用尺寸调用；尺寸/排版参数不变则跳过）。
    ///
    /// 一次 [`paging::layout_document`] 同时产出滚动渲染元素与页边界（旧实现
    /// 分开跑两遍整书段落测量，打开大书时白白多花一遍排版时间）。
    /// 仅窗口高度变化时复用已排好的元素，只重新切页（不重新排版文字）。
    ///
    /// 重排后保持「当前阅读位置不变」：旧位置由 `self.current_locator()` 给出，
    /// 重排后定位回该偏移所在页，并把滚动目标设到新布局中对应行。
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
        let al = match prefs.text_alignment {
            youmeng_core::settings::TextAlignment::Left => 0u32,
            youmeng_core::settings::TextAlignment::Justify => 1u32,
        };
        // 行测量/图片尺寸沿用固定 1000 高的虚拟页面（与 stage10 的视觉一致，只受宽/字号/字距影响）。
        let cfg_flat = PageConfig::from_prefs(prefs, width, 1000.0);
        let flat_sig = layout_sig(&cfg_flat, width, 1000.0, al, font_layout_key(prefs));
        let cfg_page = PageConfig::from_prefs(prefs, width, height);
        let page_sig = layout_sig(&cfg_page, width, height, al, font_layout_key(prefs));
        let flat_stale = self.scroll_sig != Some(flat_sig);
        if !flat_stale && self.last_layout == Some(page_sig) {
            return;
        }
        let had_layout = !self.pages.is_empty();
        let old = if !had_layout {
            self.pending_restore.unwrap_or(0)
        } else {
            self.current_locator()
        };
        self.scroll_pad_top = prefs.padding_top.max(0.0);
        let total_units = self.units.len();

        if flat_stale {
            let specs = self.build_image_specs();
            // Temporary UTF-8 view for shaping only; dropped immediately after layout.
            let text_for_layout = self.text_utf8();
            let doc = paging::layout_document(
                ctx,
                &text_for_layout,
                &cfg_flat,
                cfg_page.usable_height(),
                &self.chapter_starts,
                &specs,
            );
            self.scroll_elements = doc.elements;
            self.pages = doc.pages;
            self.rebuild_scroll_metrics();
            self.scroll_sig = Some(flat_sig);
        } else {
            // 只是高度变了：元素不变，按新可用高度重新切页。
            let image_offsets: Vec<usize> = self
                .epub_images
                .iter()
                .map(|img| img.text_offset.min(total_units))
                .collect();
            self.pages = paging::paginate_elements(
                &self.scroll_elements,
                total_units,
                cfg_page.usable_height(),
                cfg_page.line_px(),
                &self.chapter_starts,
                &image_offsets,
            );
        }

        let target = if had_layout {
            old
        } else {
            self.pending_restore.take().unwrap_or(old)
        };
        self.page_index = paging::page_index_for_locator(&self.pages, target);
        self.last_layout = Some(page_sig);
        // 记录已应用的排版参数：防抖等待期间 render_scroll 继续用这套旧参数渲染。
        self.scroll_cfg = Some(cfg_flat);
        self.scroll_usable_w = cfg_flat.usable_width();
        self.pending_layout = None;
        // 重排后把滚动位置对齐到新布局中同一 locator 所在行（首帧由 restore_locator 覆盖）。
        if !self.pages.is_empty() {
            self.pending_scroll = Some(self.scroll_y_for_locator(target));
        }
        if flat_stale {
            // egui's shaping cache held one temporary galley per paragraph during this frame.
            // They are now unreachable; trim resident pages once the compact row index is ready.
            crate::memory::trim_working_set();
        }
    }

    /// 供阅读页每帧调用：尺寸/排版参数变化时不立刻整书重排，而是等签名稳定
    /// `LAYOUT_DEBOUNCE` 后再排一次。
    ///
    /// - 拖窗口边缘改宽高：过程中只做签名比较（微秒级），停止后重排一次；
    /// - 拖设置滑条 / 连点 −＋：合并成一次重排；等待期间旧排版保持稳定显示；
    /// - 首次打开也走时间片渐进（大书不再卡 1–2 秒），正文区先显示"正在排版"。
    pub fn ensure_layout_debounced(
        &mut self,
        ctx: &egui::Context,
        prefs: &ReaderPreferences,
        width: f32,
        height: f32,
    ) {
        const LAYOUT_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(160);
        if width <= 4.0 || height <= 4.0 {
            return;
        }
        let al = match prefs.text_alignment {
            youmeng_core::settings::TextAlignment::Left => 0u32,
            youmeng_core::settings::TextAlignment::Justify => 1u32,
        };
        let cfg_flat = PageConfig::from_prefs(prefs, width, 1000.0);
        let flat_sig = layout_sig(&cfg_flat, width, 1000.0, al, font_layout_key(prefs));
        let cfg_page = PageConfig::from_prefs(prefs, width, height);
        let page_sig = layout_sig(&cfg_page, width, height, al, font_layout_key(prefs));
        if self.scroll_sig == Some(flat_sig) && self.last_layout == Some(page_sig) {
            self.pending_layout = None;
            self.progressive = None;
            return;
        }
        // 首次排版也走时间片渐进：打开大书不再同步卡住 1–2 秒，
        // 正文区先显示"正在排版"，排完自动显示并回到恢复位置。
        // 宽度变化（都包含在 flat_sig 内）需要整书重新整形：大书约 1 秒。
        // 首次打开（scroll_cfg 还是 None）在下面同步排一次；之后一律走时间片渐进重排，
        // 每帧最多花 `PROGRESS_BUDGET`，界面保持可响应（不再停顿 1–2 秒）。
        let needs_flat_relayout = self.scroll_sig != Some(flat_sig);
        let now = std::time::Instant::now();
        // 已有渐进任务时：无论防抖是否到期，都继续推进它（同一目标宽度）。
        let job_running = self.progressive.is_some();
        match self.pending_layout {
            Some((pf, pp, deadline)) if pf == flat_sig && pp == page_sig => {
                if job_running || now >= deadline {
                    if needs_flat_relayout || job_running {
                        self.step_progressive_layout(
                            ctx, prefs, width, height, flat_sig, page_sig, &cfg_flat,
                        );
                    } else {
                        // 只是高度变化：`paginate_elements` ~1ms，同步即可。
                        self.ensure_measured(ctx, prefs, width, height);
                    }
                } else {
                    ctx.request_repaint_after(deadline.saturating_duration_since(now));
                }
            }
            _ => {
                // 签名变了（拖动窗口 / 改了设置）：登记新的待重排目标。
                //
                // 关键：**不要**在这里丢弃正在进行的渐进任务。每次拖动都会产生
                // 新的宽度签名，若每次都重启整书整形，窗口会一直重绘（闪烁）。
                // 这里只推迟防抖截止时间，让正在跑的整形先跑完；停下后再排一次。
                //
                // 首次打开（还没有任何已应用的排版）没有「旧排版要保持稳定」的问题，
                // 直接开排：不让用户白等 160ms 防抖。
                if self.scroll_sig.is_none() && self.last_layout.is_none() {
                    self.pending_layout = Some((flat_sig, page_sig, now));
                    ctx.request_repaint();
                } else {
                    self.pending_layout = Some((flat_sig, page_sig, now + LAYOUT_DEBOUNCE));
                    ctx.request_repaint_after(LAYOUT_DEBOUNCE);
                }
            }
        }
        // 渐进重排进行中：下一帧继续（16ms ≈ 60fps）。
        // 不要用 1ms：软件渲染下会以近千 fps 连续重绘，表现为窗口持续闪烁。
        if self.progressive.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// 渐进式整书重排：启动或推进一帧的时间片。
    ///
    /// - 若已有同一 `flat_sig` 的渐进任务 → 继续做一小块；
    /// - 若没有 → 新建（复用缓存的 UTF-8 正文快照）；
    /// - 完成后一次性装入 `scroll_elements` / `pages` 并回到同一 locator。
    #[allow(clippy::too_many_arguments)]
    fn step_progressive_layout(
        &mut self,
        ctx: &egui::Context,
        prefs: &ReaderPreferences,
        width: f32,
        height: f32,
        flat_sig: LayoutSig,
        page_sig: LayoutSig,
        cfg_flat: &PageConfig,
    ) {
        /// 一帧最多给重排的时间：约 8ms（留足绘制 + 事件处理）。
        const PROGRESS_BUDGET: std::time::Duration = std::time::Duration::from_millis(8);
        /// 两个时间片之间的等待。旧值 16ms 让 8ms 的时间片只占 1/3 的墙钟时间
        /// （380 万字的书整本排完要 3 秒多）；3ms 让墙钟 ≈ CPU 时间，仍留出绘制余量。
        const PROGRESS_FRAME_DELAY: std::time::Duration = std::time::Duration::from_millis(3);

        // 目标宽度与当前任务不一致时（用户还在拖窗口）：
        // 先把当前整形跑完（它很快，且避免反复重启），完成后再按新宽度重排。
        let same_job = match self.progressive.as_ref() {
            Some(j) => j.flat_sig == flat_sig && j.page_sig == page_sig,
            None => false,
        };
        if !same_job {
            if self.progressive.is_some() {
                // 继续推进旧任务，不重建。
                let done = {
                    let job = self.progressive.as_mut().unwrap();
                    job.builder.step(ctx, PROGRESS_BUDGET)
                };
                ctx.request_repaint_after(PROGRESS_FRAME_DELAY);
                if !done {
                    return;
                }
                // 旧任务完成：丢弃它的结果，等下一次防抖到期后按新宽度重排。
                self.progressive = None;
                self.scroll_sig = None;
                return;
            }
            // 新任务：先取 / 建 UTF-8 正文快照（Arc 共享给每片，不重复造 11MB 字符串）。
            let text = match self.text_utf8_cache.as_ref() {
                Some(t) => std::sync::Arc::clone(t),
                None => {
                    let t = std::sync::Arc::new(self.text_utf8());
                    self.text_utf8_cache = Some(std::sync::Arc::clone(&t));
                    t
                }
            };

            // 先用磁盘缓存：同一本书 + 同一排版参数 + 同一窗口尺寸时，直接复用上次的行与分页
            // （380 万字的书整本整形约 1 秒，缓存命中只要几十毫秒）。
            let cache_key = layout_cache::key(
                self.book_id,
                &flat_sig,
                &page_sig,
                self.units.len(),
                layout_cache::text_fingerprint(&text),
            );
            if let Some((elements, pages)) = layout_cache::load_from(&layout_cache::cache_dir(&cache_root()), cache_key)
            {
                let old_locator = if self.pages.is_empty() {
                    self.restore_target
                } else {
                    self.current_locator()
                };
                self.install_layout(elements, pages, *cfg_flat, old_locator);
                self.scroll_sig = Some(flat_sig);
                self.last_layout = Some(page_sig);
                self.pending_layout = None;
                crate::diag::log_line(&format!("layout: cache hit at {} ms", crate::diag::ms_since_start()));
                return;
            }

            crate::diag::log_line(&format!("layout: progressive relayout start at {} ms", crate::diag::ms_since_start()));
            let specs = self.build_image_specs();
            let old_locator = if self.pages.is_empty() {
                self.restore_target
            } else {
                self.current_locator()
            };
            let builder =
                paging::ProgressiveFlat::new(text, cfg_flat, &self.chapter_starts, &specs);
            self.progressive = Some(ProgressiveLayoutJob {
                builder,
                flat_sig,
                page_sig,
                cfg_flat: *cfg_flat,
                old_locator,
                usable_height: PageConfig::from_prefs(prefs, width, height).usable_height(),
                preview_installed: false,
                cache_key,
            });
        }

        let done = {
            let job = self.progressive.as_mut().unwrap();
            job.builder.step(ctx, PROGRESS_BUDGET)
        };
        if !done {
            // 首次打开：已排好的部分先装上，正文立刻可见，不再干等整本排完。
            self.publish_layout_preview();
            ctx.request_repaint_after(PROGRESS_FRAME_DELAY);
            return;
        }
        // 完成：取出 builder 的结果并安装（与 ensure_measured 的 flat 分支同一套后处理）。
        let Some(job) = self.progressive.take() else {
            return;
        };
        let flat = job.builder.finish();

        // 由 flat 生成页边界（与 layout_document 同一套切页规则）。
        let doc = paging::partition_flat(
            flat,
            self.units.len(),
            job.usable_height,
            job.cfg_flat.line_px(),
        );

        // 用「此刻」的阅读位置（用户在渐进重排期间可能滚过），而不是任务启动时的位置；
        // 若此刻算出来是 0（异常），回退到启动时记下的 locator。
        let cur = self.current_locator();
        let old_locator = if cur > 0 { cur } else { job.old_locator };
        let cache_key = job.cache_key;
        let flat_sig = job.flat_sig;
        let page_sig = job.page_sig;
        let cfg_flat = job.cfg_flat;
        let elements = doc.elements;
        let pages = doc.pages;
        self.install_layout(elements, pages, cfg_flat, old_locator);
        self.scroll_sig = Some(flat_sig);
        self.last_layout = Some(page_sig);
        self.pending_layout = None;
        crate::memory::trim_working_set();
        crate::diag::log_line(&format!("layout: progressive relayout installed at {} ms", crate::diag::ms_since_start()));

        // 排版结果异步落盘，下次打开同一本书直接命中缓存（写盘不能卡帧）。
        let elements = self.scroll_elements.clone();
        let pages = self.pages.clone();
        let dir = layout_cache::cache_dir(&cache_root());
        std::thread::spawn(move || layout_cache::store_to(&dir, cache_key, &elements, &pages));
    }

    /// 安装一份排版结果（行元素 + 分页），并把阅读位置落到 `locator`。
    ///
    /// 渐进排版的「完成安装」、磁盘缓存命中共用同一套后处理，避免两条路径行为不一致。
    fn install_layout(
        &mut self,
        elements: Vec<paging::PageElement>,
        pages: Vec<(usize, usize)>,
        cfg: PageConfig,
        locator: usize,
    ) {
        self.scroll_elements = elements;
        self.pages = pages;
        self.rebuild_scroll_metrics();
        self.scroll_cfg = Some(cfg);
        self.scroll_usable_w = cfg.usable_width();
        self.scroll_pad_top = cfg.padding_top.max(0.0);
        self.page_index = paging::page_index_for_locator(&self.pages, locator);
        if !self.pages.is_empty() {
            self.pending_scroll = Some(self.scroll_y_for_locator(locator));
        }
    }

    /// 渐进排版期间的「预览安装」：把**已经排好的那一段**装进会话，让正文立刻可见。
    ///
    /// 只在两个条件同时满足时做：
    /// 1. 当前没有任何排版（首次打开；窗口缩放时旧排版还在，不能覆盖）；
    /// 2. 已排好的行覆盖了应当显示的阅读位置（否则会先显示开头、随后跳到真实位置）。
    ///
    /// 预览不写 `scroll_sig`/`last_layout`：整本排完后仍会走「完成安装」。
    fn publish_layout_preview(&mut self) {
        let prepared = {
            let Some(job) = self.progressive.as_ref() else {
                return;
            };
            if job.preview_installed || !self.scroll_elements.is_empty() {
                return;
            }
            let rows = job.builder.rows();
            let Some(last) = rows.last() else {
                return;
            };
            // 阅读位置在已排好的范围内（或就在开头）才预览。
            if self.restore_target > 0 && last.end() < self.restore_target {
                return;
            }
            Some((rows.to_vec(), job.usable_height, job.cfg_flat))
        };
        let Some((flat, usable_height, cfg_flat)) = prepared else {
            return;
        };
        if let Some(job) = self.progressive.as_mut() {
            job.preview_installed = true;
        }
        let doc = paging::partition_flat(flat, self.units.len(), usable_height, cfg_flat.line_px());
        let locator = self.restore_target;
        self.install_layout(doc.elements, doc.pages, cfg_flat, locator);
        crate::diag::log_line(&format!("layout: preview installed at {} ms ({} rows)", crate::diag::ms_since_start(), self.scroll_elements.len()));
    }

    /// 由 `scroll_elements` 重建每行顶边累计表（渲染虚拟化 + locator 二分查找用）。
    pub fn rebuild_scroll_metrics(&mut self) {
        self.scroll_tops.clear();
        self.scroll_tops.reserve(self.scroll_elements.len());
        let mut acc = 0.0f32;
        for e in &self.scroll_elements {
            self.scroll_tops.push(acc);
            acc += e.height();
        }
        self.scroll_total_h = acc;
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

    /// 取走「打开书籍时待恢复的进度」（一次性）。
    pub fn take_pending_restore(&mut self) -> Option<usize> {
        self.pending_restore.take()
    }

    /// 把待恢复进度换算成一次性滚动目标（需在 `ensure_measured` 之后调用）。
    pub fn restore_locator(&mut self, locator: usize) {
        self.restore_target = locator;
        if self.scroll_elements.is_empty() {
            self.pending_restore = Some(locator);
            return;
        }
        self.page_index = paging::page_index_for_locator(&self.pages, locator);
        self.pending_scroll = Some(self.scroll_y_for_locator(locator));
    }

    /// 跳转到指定 UTF-16 偏移所在页。
    pub fn goto_locator(&mut self, locator: usize) {
        self.restore_target = locator;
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
    Window,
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
    pub recording_command: Option<(youmeng_core::prefs_ext::ReaderCommand, bool)>,
    pub settings_page_tab: SettingsPageTab,
    /// 第一帧是否已写日志（`GUI: first frame rendered` + GL 版本），只写一次。
    first_frame_logged: bool,
    /// 已应用到 egui 的明暗主题。只在真正变化时 set_theme / 重写 Style，
    /// 避免每帧克隆整份 Style 并触发无谓重绘（软件渲染下这是持续负载）。
    applied_dark: Option<bool>,
    /// 当前 toast 文本首次显示的时刻（浮层自动消失用）。
    toast_since: std::time::Instant,
    /// 上一次看到的 toast 文本（检测新消息以重置计时）。
    toast_shown: Option<String>,
    /// 窗口入口偏好：在状态栏（任务栏）/ 托盘栏显示图标，至少保留一个。
    pub window_prefs: crate::shell::WindowShellPrefs,
    /// 老板键（系统级全局热键）设置：隐藏到托盘 / 退出应用。
    pub boss_key: BossKeyPrefs,
    /// 正在录制老板键组合（设置页按下按键时捕获）。
    pub boss_recording: bool,
    /// 性能优先 / 显卡加速偏好（显卡加速下一次启动生效）。
    pub performance: crate::performance::PerformancePreferences,
    /// Windows 外壳控制器：任务栏按钮（ITaskbarList）与托盘图标（Shell_NotifyIconW）。
    shell: crate::shell::ShellController,
    /// 异步导入任务（书架页持有；工作线程 + 进度面板）。
    pub import_job: import_job::ImportJob,
    /// 书架右键删除确认中的书籍（跨帧保存，直到确认/取消）。
    pub shelf_delete_candidate: Option<(i64, String)>,
    /// 窗口大小持久化：从 ViewportInfo.inner_rect 观察尺寸，稳定后写回 KV；
    /// 退出时 flush 补写最后一次尺寸。
    window_size: crate::window::WindowSizeTracker,
    /// 上次写入数据库的窗口尺寸（用于 on_exit 比较）。
    last_window_size: Option<[f32; 2]>,
    /// 阅读器最近一次看到的视口内尺寸；变化时显式使旧排版失效。
    reader_viewport_size: Option<[f32; 2]>,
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
        // Repair legacy EPUB imports that accidentally included XHTML `<head><title>`
        // as body text (each heading appeared twice). Runs once; locators are rebased.
        match store.migrate_legacy_epub_head_titles() {
            Ok(n) if n > 0 => crate::diag::log_line(&format!(
                "migration: repaired {} EPUB book(s) with duplicate head titles",
                n
            )),
            Ok(_) => {}
            Err(e) => crate::diag::log_line(&format!("migration: legacy EPUB repair failed: {e}")),
        }
        // 全局偏好（item_id=0）作为新书的默认模板。
        let prefs = store.load_preferences().unwrap_or_default();
        let shelf_books = store.list_books().unwrap_or_default();
        let available_fonts = theme::user_font_files(&data_root);

        // 应用级设置。
        let app_theme = store.load_app_theme().unwrap_or_default();
        let input_bindings = store.load_input_bindings().unwrap_or_default();
        let auto_read_prefs = store.load_auto_read().unwrap_or_default();
        let window_prefs = crate::shell::load(&store);
        let boss_key = store
            .get_app_json::<BossKeyPrefs>(crate::shell::KEY_BOSS_KEY)
            .ok()
            .flatten()
            .unwrap_or_default()
            .sanitized();
        let performance = crate::performance::load(&store);
        crate::performance::apply_process_priority(performance.priority_boost);
        theme::apply_app_theme(&cc.egui_ctx, app_theme);
        let applied_dark = Some(theme::resolve_dark(&cc.egui_ctx, app_theme));
        let saved_window_size = crate::window::load(&store);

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
            applied_dark,
            toast_since: std::time::Instant::now(),
            toast_shown: None,
            window_prefs,
            boss_key,
            boss_recording: false,
            performance,
            shell: crate::shell::ShellController::new(),
            import_job: import_job::ImportJob::new(),
            shelf_delete_candidate: None,
            window_size: crate::window::WindowSizeTracker::with_saved(saved_window_size),
            last_window_size: None,
            reader_viewport_size: None,
        }
    }

    /// 视口改变时主动使阅读排版失效，兼容最大化/还原以及某些平台只在下一帧
    /// 更新 CentralPanel 尺寸的情况。`scroll_cfg` 保留用于渐进期间稳定显示。
    ///
    /// 注意：尺寸比较必须带容差。winit 在同一窗口内会给出极小的亚像素抖动
    /// （例如 960.0 与 960.0001），若按"完全相等"判断，每帧都会判定为尺寸变化，
    /// 于是每帧取消并重启渐进排版 —— 表现为窗口持续闪烁、CPU 占用高。
    ///
    /// 另外：**拖动窗口过程中不丢弃正在进行的渐进任务**，只把"待重排"的截止时间
    /// 推后。这样一次拖动只会在停下后触发一次重排，而不是每个像素都重启整书整形。
    fn invalidate_reader_layout_for_viewport(&mut self, size: [f32; 2]) {
        const EPS: f32 = 0.5;
        let previous = self.reader_viewport_size;
        let changed = match previous {
            None => true,
            Some(p) => (p[0] - size[0]).abs() > EPS || (p[1] - size[1]).abs() > EPS,
        };
        if !changed {
            return;
        }
        self.reader_viewport_size = Some(size);
        let Some(sess) = self.reader.as_mut() else {
            return;
        };
        if previous.map(|p| (p[0] - size[0]).abs() > EPS).unwrap_or(true) {
            sess.scroll_sig = None;
            sess.last_layout = None;
        } else {
            sess.last_layout = None;
        }
        // 只重置防抖截止时间，不清 progressive：正在跑的整形继续跑完，
        // 拖动停下后再用新宽度重排一次。
        sess.pending_layout = None;
        crate::diag::log_line(&format!(
            "viewport: {:?} -> {:.0}x{:.0}, invalidate reader layout",
            previous, size[0], size[1]
        ));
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

    /// 从文件对话框导入 .ttf/.otf：先解析校验，再复制到 `<data>/fonts`，立即选用。
    fn import_font_file(&mut self) {
        let Some(src) = rfd::FileDialog::new()
            .add_filter("字体文件", &["ttf", "otf"])
            .pick_file()
        else {
            return;
        };
        let imported = match theme::install_font(&self.data_root, &src) {
            Ok(v) => v,
            Err(e) => {
                self.toast = Some(e);
                return;
            }
        };
        let name = imported.name;
        self.available_fonts = theme::user_font_files(&self.data_root);
        self.prefs.font_id = Some(name.clone());
        self.persist_prefs();
        self.toast = Some(if imported.missing_common {
            format!("已导入 {name}；缺少的中文字形将自动使用内置字体补齐")
        } else {
            format!("已导入并启用字体：{name}")
        });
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
                // 已持久化目录的书（EPUB nav/NCX）跳过正则扫描，避免打开时重复
                // 扫描数百万字导致卡顿；TXT 仍走正则扫描。
                let persisted = self.store.list_toc_entries(id).ok().filter(|v| !v.is_empty());
                let mut sess = if persisted.is_some() {
                    ReaderSession::new_without_scan(id, title.clone(), text, restore)
                } else {
                    ReaderSession::new(id, title.clone(), text, restore)
                };
                sess.format = format;
                sess.view_mode = view_mode;
                crate::diag::log_line(&format!("mode: {:?} (book opened)", sess.view_mode));
                // 若已持久化目录（例如 EPUB 的 nav/NCX），优先使用它覆盖 TXT 正则扫描结果。
                if let Some(entries) = persisted {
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
                // EPUB 插图清单（落盘资产）随会话加载。
                if format == BookFormat::Epub {
                    sess.epub_images = self.store.load_book_images(id).unwrap_or_default();
                }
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
        // 性能采样（YOUMENG_PERF=1）：每 60 帧输出一次实测帧率 / 平均帧耗时 / 字形图集占用。
        // 用于定位「空闲却在狂刷帧」「图集反复重建」这类 CPU 问题。
        if crate::diag::perf_logging_enabled() {
            static PERF: std::sync::Mutex<Option<(std::time::Instant, u64)>> =
                std::sync::Mutex::new(None);
            if let Ok(mut g) = PERF.lock() {
                match *g {
                    None => *g = Some((std::time::Instant::now(), frame_no)),
                    Some((t0, n0)) => {
                        if frame_no - n0 >= 60 {
                            let now = std::time::Instant::now();
                            let dt = now.duration_since(t0).as_secs_f32().max(1e-6);
                            let fps = (frame_no - n0) as f32 / dt;
                            let [aw, ah] = ctx.fonts(|f| f.font_image_size());
                            let fill = ctx.fonts(|f| f.font_atlas_fill_ratio());
                            let mode = self
                                .reader
                                .as_ref()
                                .map(|r| format!("{:?}", r.view_mode))
                                .unwrap_or_else(|| "-".to_string());
                            let auto = if self.auto_read.running() {
                                "running"
                            } else if self.auto_read.paused {
                                "paused"
                            } else if self.auto_read.active {
                                "active"
                            } else {
                                "off"
                            };
                            // egui 在 request_repaint_after 里会减去 predicted_dt（见 egui
                            // context.rs），如果它大于我们请求的间隔，请求就会退化成「立即重绘」。
                            // 这三个 dt 是定位「帧率不受控」的关键数据。
                            let (pred, stable, unstable) = ctx.input(|i| {
                                (i.predicted_dt, i.stable_dt, i.unstable_dt)
                            });
                            crate::diag::log_line(&format!(
                                "perf: frame={frame_no} fps={fps:.1} frame_ms={:.2} atlas={aw}x{ah} fill={fill:.3} mode={mode} auto={auto} speed={} pred_dt={:.1}ms stable={:.1}ms unstable={:.1}ms",
                                1000.0 / fps.max(0.001),
                                self.auto_read_prefs.vertical_speed,
                                pred * 1000.0,
                                stable * 1000.0,
                                unstable * 1000.0
                            ));
                            *g = Some((now, frame_no));
                        }
                    }
                }
            }
        }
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

        // Windows 窗口入口：读取主窗口 HWND → 应用任务栏按钮/托盘图标偏好
        // （值没变时 ShellController 内部直接返回，不重复调系统 API）。
        #[cfg(windows)]
        {
            use raw_window_handle::HasWindowHandle;
            if let Ok(handle) = frame.window_handle() {
                if let raw_window_handle::RawWindowHandle::Win32(win32) = handle.as_raw() {
                    // 录制老板键期间临时注销热键：否则按到旧组合键会直接触发隐藏/退出。
                    let boss = if self.boss_recording {
                        crate::shell::suspended(&self.boss_key)
                    } else {
                        self.boss_key.clone()
                    };
                    self.shell.apply(win32.hwnd.get(), self.window_prefs, &boss);
                }
            }
        }
        // 右上角 X：默认「隐藏到托盘」而不是退出（退出走托盘菜单，或把老板键设成「退出应用」）。
        // 只有托盘图标被关掉时才允许 X 直接退出 —— 否则窗口藏起来就再也找不回来了。
        if ctx.input(|i| i.viewport().close_requested()) {
            if crate::shell::take_quit_request() {
                crate::diag::log_line("window: close allowed (quit requested)");
            } else if self.window_prefs.show_tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                crate::shell::hide_to_tray(ctx);
            } else {
                crate::diag::log_line("window: close (tray disabled, cannot hide)");
            }
        }
        // 老板键（系统级热键）：窗口过程只登记意图，这里执行。放在这里而不是窗口过程里，
        // 是因为在自己的消息处理中 SW_HIDE 会让事件循环空转（隐藏后仍吃满一个核）。
        match crate::shell::take_boss_action() {
            Some(crate::shell::BossAction::Hide) => {
                crate::diag::log_line("window: boss key hide");
                crate::shell::hide_to_tray(ctx);
            }
            // 退出动作在窗口过程里直接完成（不依赖下一帧，隐藏状态下也能退）。
            Some(crate::shell::BossAction::Quit) | None => {}
        }
        #[cfg(not(windows))]
        {
            let _ = &frame;
        }

        // 应用主题即时生效：只在明暗实际变化（或首帧）时重写 egui Style。
        // 旧实现每帧 set_theme + 重建 Visuals/Style，是空闲时的持续无谓开销。
        let dark = theme::resolve_dark(ctx, self.app_theme);
        if self.applied_dark != Some(dark) {
            theme::apply_app_theme(ctx, self.app_theme);
            self.applied_dark = Some(dark);
        }

        // 显式监听窗口内尺寸变化；不要仅依赖 render_scroll 的布局签名发现 resize。
        if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
            self.invalidate_reader_layout_for_viewport([rect.width(), rect.height()]);
        }

        // 全局 toast：**悬浮浮层**（Area），不占布局、不挤压正文与书架；4 秒自动消失。
        // 打开书籍不再弹「已打开…」提示；只有错误/导入结果等需要反馈时才出现。
        if let Some(t) = self.toast.clone() {
            if self.toast_shown.as_deref() != Some(t.as_str()) {
                self.toast_shown = Some(t.clone());
                self.toast_since = std::time::Instant::now();
            }
            let elapsed = self.toast_since.elapsed();
            let ttl = std::time::Duration::from_secs(4);
            if elapsed >= ttl {
                self.toast = None;
                self.toast_shown = None;
            } else {
                ctx.request_repaint_after(ttl - elapsed);
                let mut clear = false;
                let text = t.clone();
                egui::Area::new(egui::Id::new("toast_overlay"))
                    .order(egui::Order::Foreground)
                    // 浮在阅读器底部 chrome 之上，避免遮住底栏按钮。
                    .anchor(
                        egui::Align2::CENTER_BOTTOM,
                        egui::vec2(0.0, -(theme::tokens::READER_BOTTOM_ITEM_HEIGHT + 34.0)),
                    )
                    .interactable(true)
                    .show(ctx, |ui| {
                        let p = theme::current_palette(ui.ctx());
                        egui::Frame::none()
                            .fill(p.surface_container_high)
                            .rounding(egui::Rounding::same(12.0))
                            .inner_margin(egui::Margin::symmetric(16.0, 8.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(text)
                                            .size(theme::tokens::FONT_BODY_SMALL)
                                            .color(p.on_surface_variant),
                                    );
                                    if widgets::outlined_button(ui, &p, "知道了").clicked() {
                                        clear = true;
                                    }
                                });
                            });
                    });
                if clear {
                    self.toast = None;
                    self.toast_shown = None;
                }
            }
        } else {
            self.toast_shown = None;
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
                let mut import_font = false;
                let prefs_before = self.prefs.clone();
                if let Some(sess) = self.reader.as_mut() {
                    let action = reader::show(
                        ctx,
                        &self.store,
                        &mut self.prefs,
                        sess,
                        &mut self.toast,
                        &self.available_fonts,
                        &mut self.auto_read_prefs,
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
                        reader::ReaderAction::ImportFont => {
                            import_font = true;
                        }
                    }
                } else {
                    go_back = true;
                }
                // 设置变化立即持久化（逐本）。
                if import_font {
                    self.import_font_file();
                }
                if self.prefs != prefs_before {
                    self.persist_prefs();
                }
                if go_back {
                    crate::power::reset();
                    self.snapshot_global_template();
                    self.reader = None;
                    self.screen = Screen::Shelf;
                    crate::memory::trim_working_set();
                    self.shelf_books = self.store.list_books().unwrap_or_default();
                }
            }
        }

        if verbose {
            crate::diag::log_line(&format!("frame {frame_no} update end"));
        }

        // 窗口大小持久化：从 ViewportInfo.inner_rect 取当前内尺寸（逻辑点）。
        // 尺寸稳定 400ms 后才写 KV（拖动过程中不写库）；exit 时 on_exit 再 flush。
        let inner = ctx.input(|i| i.viewport().inner_rect);
        if let Some(r) = inner {
            let size = [r.width(), r.height()];
            if let Some(wrote) = self.window_size.observe(size, std::time::Instant::now()) {
                if self.last_window_size != Some(wrote) {
                    let _ = self.store.set_app_json(crate::window::KEY_WINDOW_SIZE, &wrote);
                    self.last_window_size = Some(wrote);
                }
            }
        }
        // 没写库但因缩放请求重绘时，确保在稳定时刻能醒来写回（定时重绘）。
        if self.window_size.is_pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    /// 退出前补写窗口大小（eframe 关闭时调用一次）。
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::power::reset();
        let wrote = self.window_size.flush();
        if let Some(wrote) = wrote {
            let _ = self.store.set_app_json(crate::window::KEY_WINDOW_SIZE, &wrote);
            self.last_window_size = Some(wrote);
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
                    top: 0.0,
                    bottom: 0.0,
                }))
                .exact_width(theme::tokens::SIDEBAR_WIDTH)
                .resizable(false)
                .show(ctx, |ui| {
                    let p = theme::current_palette(ui.ctx());
                    // 品牌区：40×40 自定义「柚」图标（与 exe / 窗口 / 托盘同一张图），
                    // 不再用旧的 bookshelf 线框。
                    ui.add_space(26.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        let (mark, _) = ui.allocate_exact_size(
                            egui::vec2(40.0, 40.0),
                            egui::Sense::hover(),
                        );
                        let brand = crate::icon::brand_texture(ui.ctx());
                        ui.painter().image(
                            brand.id(),
                            mark,
                            egui::Rect::from_min_max(
                                egui::pos2(0.0, 0.0),
                                egui::pos2(1.0, 1.0),
                            ),
                            egui::Color32::WHITE,
                        );
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new("Youmeng Reader")
                                .size(theme::tokens::FONT_TITLE_MEDIUM)
                                .color(p.on_surface),
                        );
                    });
                    ui.add_space(18.0);
                    ui.add_space(3.0);
                    if widgets::sidebar_item(ui, &p, "bookshelf", "书架", current == Screen::Shelf).clicked() {
                        nav_to = Some(Screen::Shelf);
                    }
                    ui.add_space(3.0);
                    if widgets::sidebar_item(ui, &p, "person", "我的", current == Screen::Me).clicked() {
                        nav_to = Some(Screen::Me);
                    }
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        ui.add_space(20.0);
                        ui.add_space(8.0);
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
                        if shell_bottom_item(ui, &p, w, "bookshelf", "书架", current == Screen::Shelf) {
                            nav_to = Some(Screen::Shelf);
                        }
                        if shell_bottom_item(ui, &p, w, "person", "我的", current == Screen::Me) {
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
                            &mut self.shelf_delete_candidate,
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
                let labels = ["应用主题", "按键绑定", "AutoRead", "窗口与托盘"];
                let mut idx = match new_tab {
                    SettingsPageTab::Theme => 0,
                    SettingsPageTab::KeyBindings => 1,
                    SettingsPageTab::AutoRead => 2,
                    SettingsPageTab::Window => 3,
                };
                if widgets::segmented(ui, &p, &labels, &mut idx) {
                    new_tab = match idx {
                        1 => SettingsPageTab::KeyBindings,
                        2 => SettingsPageTab::AutoRead,
                        3 => SettingsPageTab::Window,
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
        let mut window_changed = false;
        let mut boss_key_changed = false;
        let mut performance_changed = false;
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
                    SettingsPageTab::Window => {
                        let (shell_changed, boss_changed, perf_changed) =
                            app_settings_ui::window_shell_page(
                                ui,
                                ctx,
                                &mut self.window_prefs,
                                &mut self.boss_key,
                                &mut self.boss_recording,
                                &mut self.performance,
                                &mut self.toast,
                            );
                        window_changed = shell_changed;
                        boss_key_changed = boss_changed;
                        performance_changed = perf_changed;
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
        if window_changed {
            let _ = self
                .store
                .set_app_json(crate::shell::KEY_SHOW_TASKBAR, &self.window_prefs.show_taskbar);
            let _ = self
                .store
                .set_app_json(crate::shell::KEY_SHOW_TRAY, &self.window_prefs.show_tray);
            // 立即生效（下一帧 update 也会再走一次缓存命中的 apply）。
            if let Some(hwnd) = self.shell.current_hwnd() {
                self.shell.apply(hwnd, self.window_prefs, &self.boss_key);
            }
        }
        if boss_key_changed {
            self.boss_key = self.boss_key.clone().sanitized();
            let _ = self
                .store
                .set_app_json(crate::shell::KEY_BOSS_KEY, &self.boss_key);
            // 立即重注册（新组合键马上可用，旧组合键立刻失效）。
            if let Some(hwnd) = self.shell.current_hwnd() {
                self.shell.apply(hwnd, self.window_prefs, &self.boss_key);
            }
        }
        if performance_changed {
            let _ = self.store.set_app_json(
                crate::performance::KEY_PRIORITY_BOOST,
                &self.performance.priority_boost,
            );
            let _ = self.store.set_app_json(
                crate::performance::KEY_HARDWARE_GL,
                &self.performance.hardware_gl,
            );
            crate::performance::apply_process_priority(self.performance.priority_boost);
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

/// 「我的」页：应用设置入口（本地书库入口已按需求移除，书架从侧栏/底栏进入）。
fn me_surface(ui: &mut egui::Ui, p: &theme::Palette, books_count: usize) -> MeAction {
    let mut action = MeAction::None;
    let _ = books_count;
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new("个人阅读信息与应用设置")
            .size(theme::tokens::FONT_BODY_MEDIUM)
            .color(p.on_surface_variant),
    );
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
    ui.add_space(12.0);
    if widgets::list_tile(ui, p, "▣", "窗口与托盘", "在状态栏 / 托盘栏显示应用图标", true).clicked() {
        action = MeAction::OpenSettings(SettingsPageTab::Window);
    }

    ui.add_space(20.0);
    ui.label(
        egui::RichText::new("每本书的字号、间距、边距和主题可在 Reader 中通过 Aa 调整。")
            .size(theme::tokens::FONT_BODY_SMALL)
            .color(p.on_surface_variant),
    );
    action
}
