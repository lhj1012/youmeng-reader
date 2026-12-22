//! 真实字体测量的行粒度分页（app 层，依赖 egui 文本布局）。
//!
//! 思路：把正文按 `\n` 拆成段落，逐段用 `egui` 的 `Fonts::layout_job` 生成
//! [`Galley`]；`galley.rows` 给出每一行（软换行 + 硬换行）的行高与字符覆盖范围。
//!
//! 分页产出从「页 = 字符区间」扩展为「页 = 渲染元素序列」：
//! - [`PageElement::TextRow`]：一行文本（UTF-16 码元区间 `[start,end)` + 行高）；
//! - [`PageElement::ImageBlock`]：一张插图块（图片索引 + 已算好的显示宽高）。
//!
//! 图片块作为**不可分割单元**参与分页：若当前页剩余高度放不下该块（+ 至少一行文本），
//! 就把图片连同其后内容推到下一页开头，绝不把一张图片切成两半。
//!
//! 正文里的 `\u{FFFC}`（插图占位符）不计入可见字符宽度：
//! 排版时直接把它从显示文本里剔除（[`visible_text_width`] 也是同一规则）。

use egui::text::LayoutJob;
use egui::{Color32, Context, FontId, TextFormat};
use youmeng_core::settings::ReaderPreferences;

/// 一页的排版参数（像素）。
#[derive(Debug, Clone, Copy)]
pub struct PageConfig {
    pub page_width: f32,
    pub page_height: f32,
    pub font_size: f32,
    /// 行高倍数（相对字号）。
    pub line_height: f32,
    /// 段间距（像素）。
    pub paragraph_spacing: f32,
    /// 首行缩进（像素）。
    pub first_line_indent: f32,
    pub padding_left: f32,
    pub padding_right: f32,
    pub padding_top: f32,
    pub padding_bottom: f32,
    /// 字距（relative，0 为默认；>0 加宽、<0 收紧）。用于测量与渲染。
    pub letter_spacing: f32,
}

impl PageConfig {
    pub fn from_prefs(prefs: &ReaderPreferences, width: f32, height: f32) -> Self {
        Self {
            page_width: width,
            page_height: height,
            font_size: prefs.font_size.max(6.0),
            line_height: prefs.line_height.max(0.8),
            paragraph_spacing: prefs.paragraph_spacing.max(0.0),
            // UI value is in Chinese-character widths (em); layout stores pixels.
            first_line_indent: prefs.first_line_indent.max(0.0) * prefs.font_size.max(6.0),
            padding_left: prefs.padding_left.max(0.0),
            padding_right: prefs.padding_right.max(0.0),
            padding_top: prefs.padding_top.max(0.0),
            padding_bottom: prefs.padding_bottom.max(0.0),
            letter_spacing: prefs.letter_spacing,
        }
    }

    /// 每段文本的 `TextFormat`（含字号、行高、字距、颜色）。
    pub fn text_format(&self, color: Color32) -> TextFormat {
        TextFormat {
            font_id: FontId::proportional(self.font_size),
            color,
            line_height: Some(self.line_px()),
            extra_letter_spacing: self.letter_spacing,
            ..Default::default()
        }
    }

    /// Body chapter/section headings are ~32% larger than body text, with a proportional
    /// line box. Rendering adds a sub-pixel synthetic bold pass (egui has no weight axis).
    pub fn heading_font_px(&self) -> f32 {
        self.font_size + 2.0
    }

    pub fn heading_line_px(&self) -> f32 {
        (self.heading_font_px() * self.line_height).max(self.line_px() + 2.0)
    }

    pub fn heading_text_format(&self, color: Color32) -> TextFormat {
        TextFormat {
            font_id: FontId::proportional(self.heading_font_px()),
            color,
            line_height: Some(self.heading_line_px()),
            extra_letter_spacing: self.letter_spacing,
            ..Default::default()
        }
    }

    pub fn usable_width(&self) -> f32 {
        (self.page_width - self.padding_left - self.padding_right).max(40.0)
    }

    pub fn usable_height(&self) -> f32 {
        (self.page_height - self.padding_top - self.padding_bottom).max(40.0)
    }

    pub fn line_px(&self) -> f32 {
        (self.font_size * self.line_height).max(1.0)
    }
}

// ---------------------------------------------------------------------------
// 渲染元素模型
// ---------------------------------------------------------------------------

/// 页内一个渲染元素。
#[derive(Debug, Clone, PartialEq)]
pub enum PageElement {
    /// 一行文本。`start..end` 为全文 UTF-16 码元区间（不含软/硬换行符）。
    TextRow { start: usize, end: usize, height: f32, indent: f32, heading: bool },
    /// 一张插图块。`image_index` 指向会话的 `epub_images` 下标；
    /// `width`/`height` 为已按可用宽度等比缩放、并 clamp 上限后的显示尺寸。
    ImageBlock { image_index: usize, height: f32, width: f32 },
}

impl PageElement {
    /// 该元素在纵向占用的高度（像素）。
    pub fn height(&self) -> f32 {
        match self {
            PageElement::TextRow { height, .. } | PageElement::ImageBlock { height, .. } => *height,
        }
    }

    pub fn is_image(&self) -> bool {
        matches!(self, PageElement::ImageBlock { .. })
    }
}

/// 单页的渲染元素序列 + 该页覆盖的全文 UTF-16 字符区间 `[start,end)`。
#[derive(Debug, Clone, Default)]
pub struct PageLayout {
    pub start: usize,
    pub end: usize,
    pub elements: Vec<PageElement>,
}

/// 一张插图的排版输入：图片在正文的偏移、原始像素尺寸（缺尺寸时回退 alt 文本块）。
#[derive(Debug, Clone, Copy)]
pub struct ImageSpec {
    /// 图片在 `epub_images` 中的下标。
    pub index: usize,
    /// 该图片占位符 `\u{FFFC}` 在全文中的 UTF-16 偏移。
    pub text_offset: usize,
    /// 原始像素尺寸 `(w,h)`；无二进制/解码失败为 `None`（按 alt 文本块占位）。
    pub px: Option<(u32, u32)>,
}

// 内部：未分页的扁平元素（图片块附带 text_offset 便于排序/定位）。
pub enum Flat {
    Text {
        start: usize,
        end: usize,
        height: f32,
        chapter_start: bool,
        indent: f32,
        heading: bool,
    },
    Image {
        image_index: usize,
        width: f32,
        height: f32,
        text_offset: usize,
    },
}

impl Flat {
    fn start(&self) -> usize {
        match self {
            Flat::Text { start, .. } => *start,
            Flat::Image { text_offset, .. } => *text_offset,
        }
    }
}

/// 按可用宽度等比缩放图片，并把高度 clamp 到内容区高度的 60%。
fn image_dims(cfg: &PageConfig, spec: &ImageSpec) -> (f32, f32) {
    let avail_w = cfg.usable_width();
    let avail_h = cfg.usable_height();
    match spec.px {
        Some((pw, ph)) if pw > 0 && ph > 0 => {
            let ratio = ph as f32 / pw as f32;
            // 宽度 = min(可用内容宽, 原图像素宽)；高度等比。
            let mut w = avail_w.min(pw as f32);
            let mut h = w * ratio;
            let cap = avail_h * 0.6;
            if h > cap {
                h = cap;
                w = h / ratio;
            }
            (w.min(avail_w), h)
        }
        // 无图/解码失败：用一行高的 alt 文本块占位。
        _ => (avail_w, cfg.line_px() * 1.2),
    }
}

/// 去除正文中的插图占位符 `\u{FFFC}`，并返回「显示字符边界 -> 段落内 UTF-16 偏移」映射表。
///
/// 返回 `(display, boundary)`：`boundary[i]` 是 display 第 `i` 个字符边界对应的段落内
/// UTF-16 偏移（已跳过占位符占用的码元）。`boundary.len() == display.chars().count() + 1`。
fn strip_placeholders(p: &str) -> (String, Vec<usize>) {
    let mut display = String::with_capacity(p.len());
    let mut boundary: Vec<usize> = Vec::new();
    let mut local: usize = 0;
    for c in p.chars() {
        if c == '\u{FFFC}' {
            local += 1;
            continue;
        }
        boundary.push(local);
        display.push(c);
        local += c.len_utf16();
    }
    boundary.push(local);
    (display, boundary)
}

/// 生成整本书的扁平元素序列（文本行 + 图片块，图片块按 text_offset 插入到对应文本行之间）。
fn layout_flat(
    ctx: &Context,
    text: &str,
    cfg: &PageConfig,
    chapter_starts: &[usize],
    images: &[ImageSpec],
) -> Vec<Flat> {
    let total_units = text.encode_utf16().count();
    if total_units == 0 {
        return Vec::new();
    }
    let usable_w = cfg.usable_width();
    let line_px = cfg.line_px();

    let mut rows: Vec<Flat> = Vec::new();
    let mut para_start_units = 0usize;
    let para_total = text.split('\n').count();

    for (para_index, p) in text.split('\n').enumerate() {
        let _ = para_index;
        let para_len_units = p.encode_utf16().count();
        let (display, boundary) = strip_placeholders(p);

        if display.is_empty() {
            // 空段落 / 纯占位符段落：不产生可见文本行。
            para_start_units += para_len_units + 1;
            continue;
        }

        // chapter_starts are sorted: binary search for chapter-start paragraphs.
        // Those paragraphs are headings (EPUB h1/h2/nav anchors or TXT scanned chapter lines).
        let is_chapter_start = chapter_starts.binary_search(&para_start_units).is_ok();
        let para_fmt = if is_chapter_start {
            cfg.heading_text_format(Color32::WHITE)
        } else {
            cfg.text_format(Color32::WHITE)
        };

        // first_line_indent (px). Shape the first visual row at the reduced width,
        // then shape the remainder of the paragraph at the normal width. This keeps
        // measurement, wrapping and rendering consistent for every paragraph.
        let total_chars = display.chars().count();
        // 章节标题不套用正文首行缩进，标题始终从正文左边距开始。
        let indent = if !is_chapter_start && cfg.first_line_indent > 0.0 {
            cfg.first_line_indent.min((usable_w - cfg.font_size).max(0.0))
        } else {
            0.0
        };
        let mut shaped: Vec<(usize, usize, f32)> = Vec::new();
        let mut consumed_chars = 0usize;
        if indent > 0.0 {
            let first_w = (usable_w - indent).max(cfg.font_size);
            let mut job = LayoutJob::default();
            job.wrap.max_width = first_w;
            job.append(&display, 0.0, para_fmt.clone());
            let galley = ctx.fonts(|f| f.layout_job(job));
            if let Some(row) = galley.rows.first() {
                let rc = row.char_count_including_newline().min(total_chars);
                if rc > 0 {
                    let mut h = row.height();
                    if h <= 0.0 {
                        h = line_px;
                    }
                    shaped.push((0, rc, h));
                    consumed_chars = rc;
                }
            }
        }
        if consumed_chars == 0 {
            let mut job = LayoutJob::default();
            job.wrap.max_width = usable_w;
            job.append(&display, 0.0, para_fmt.clone());
            let galley = ctx.fonts(|f| f.layout_job(job));
            let mut cursor = 0usize;
            for row in &galley.rows {
                let rc = row.char_count_including_newline();
                let mut h = row.height();
                if h <= 0.0 {
                    h = line_px;
                }
                shaped.push((cursor, cursor + rc, h));
                cursor += rc;
            }
        } else if consumed_chars < total_chars {
            let byte_idx = display
                .char_indices()
                .nth(consumed_chars)
                .map(|(i, _)| i)
                .unwrap_or(display.len());
            let mut job = LayoutJob::default();
            job.wrap.max_width = usable_w;
            job.append(&display[byte_idx..], 0.0, para_fmt.clone());
            let galley = ctx.fonts(|f| f.layout_job(job));
            let mut cursor = consumed_chars;
            for row in &galley.rows {
                let rc = row.char_count_including_newline();
                let mut h = row.height();
                if h <= 0.0 {
                    h = line_px;
                }
                shaped.push((cursor, cursor + rc, h));
                cursor += rc;
            }
        }

        for (row_index, (start_char, end_char, row_h)) in shaped.into_iter().enumerate() {
            let start_u = boundary
                .get(start_char)
                .copied()
                .unwrap_or(para_len_units);
            let end_u = boundary.get(end_char).copied().unwrap_or(para_len_units);
            let global_start = para_start_units + start_u;
            let global_end = para_start_units + end_u;

            rows.push(Flat::Text {
                start: global_start,
                end: global_end,
                height: row_h,
                chapter_start: row_index == 0 && is_chapter_start,
                indent: if row_index == 0 { indent } else { 0.0 },
                heading: is_chapter_start,
            });
        }

        // 段间距附加到本段最后一行的高度上（分页与渲染共用同一套高度）。最后一段不加。
        if para_index + 1 < para_total && cfg.paragraph_spacing > 0.0 {
            if let Some(Flat::Text { height, .. }) = rows.last_mut() {
                *height += cfg.paragraph_spacing;
            }
        }

        para_start_units += para_len_units + 1;
    }

    // 插入图片块：找到第一处 `start >= text_offset` 的文本行，图片插在其前，
    // 即位于「上一段文本行之后、下一段文本行之前」（图片在正文中间，而不是末尾）。
    if !images.is_empty() {
        let mut specs: Vec<&ImageSpec> = images.iter().collect();
        specs.sort_by_key(|s| s.text_offset);
        for spec in specs {
            let (w, h) = image_dims(cfg, spec);
            let mut pos = rows.len();
            for (i, r) in rows.iter().enumerate() {
                if r.start() >= spec.text_offset {
                    pos = i;
                    break;
                }
            }
            rows.insert(
                pos,
                Flat::Image {
                    image_index: spec.index,
                    width: w,
                    height: h,
                    text_offset: spec.text_offset,
                },
            );
        }
    }

    rows
}

/// 渐进式（时间片）整书排版：把 `layout_flat` 的工作拆成可以每帧做一小块的步骤。
///
/// 背景：3.8M 字的书 `layout_document` 一次约 1 秒（主要是 `ctx.fonts().layout_job`
/// 的逐段整形），而窗口缩放 / 宽高变化必须重排一次。同步重排会把 UI 线程卡住
/// 1–2 秒。这里把「整形」这一步变成可续跑的：
/// - 调用方每帧调 [`ProgressiveFlat::step`]，每次最多花 `budget` 时间；
/// - 期间界面照常响应（仍然画着旧排版），滚轮/拖动不卡；
/// - 全部完成后用 [`ProgressiveFlat::finish`] 拿到与 `layout_flat` 完全一致的 `Flat` 序列。
///
/// 只复用 `layout_flat` 的每段算法（首行缩进 / 标题格式 / 段间距 / 图片块插入规则），
/// 结果逐字段一致（见单测 `progressive_flat_matches_layout_flat`）。
pub struct ProgressiveFlat {
    /// 本次要排的正文（UTF-8 快照；同一个 `Arc` 可被多次重排复用）。
    text: std::sync::Arc<String>,
    cfg: PageConfig,
    chapter_starts: Vec<usize>,
    images: Vec<ImageSpec>,
    /// 已处理到的字节位置（下一个段落的起点）。
    next_byte: usize,
    /// 下一个段落之前的 UTF-16 码元偏移（不含换行符）。
    para_start_units: usize,
    /// 已排出的行（与 `layout_flat` 的 rows 相同口径）。
    rows: Vec<Flat>,
    /// 总段落数（`text.split('\n').count()`）。
    para_total: usize,
    /// 总 UTF-16 码元数。
    total_units: usize,
    /// 是否已把图片块插入 rows。
    images_inserted: bool,
    done: bool,
    /// 已完成的段落索引（续跑用）。
    para_index: usize,
}

impl ProgressiveFlat {
    pub fn new(
        text: std::sync::Arc<String>,
        cfg: &PageConfig,
        chapter_starts: &[usize],
        images: &[ImageSpec],
    ) -> Self {
        let total_units = text.encode_utf16().count();
        let para_total = text.split('\n').count();
        Self {
            text,
            cfg: *cfg,
            chapter_starts: chapter_starts.to_vec(),
            images: images.to_vec(),
            next_byte: 0,
            para_start_units: 0,
            rows: Vec::new(),
            para_total,
            total_units,
            images_inserted: false,
            done: false,
            para_index: 0,
        }
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    /// 处理一段（或直到超出 `budget`）。返回是否已经全部完成。
    pub fn step(&mut self, ctx: &Context, budget: std::time::Duration) -> bool {
        if self.done {
            return true;
        }
        if self.total_units == 0 {
            self.done = true;
            return true;
        }
        let t0 = std::time::Instant::now();
        let text = std::sync::Arc::clone(&self.text);
        let bytes = text.as_bytes();
        let mut para_index = self.para_index;
        while self.next_byte < bytes.len() {
            // 段落 = 到下一个 '\n'（或文末）为止。
            let rest = &text[self.next_byte..];
            let p_end = rest.find('\n').map(|i| self.next_byte + i).unwrap_or(text.len());
            let p = &text[self.next_byte..p_end];
            let has_newline = p_end < text.len();
            let para_len_units = p.encode_utf16().count();

            let (display, boundary) = strip_placeholders(p);
            if !display.is_empty() {
                self.shape_one(ctx, p, &display, &boundary, para_index, para_len_units);
            }
            // 段间距（与 layout_flat 相同：最后一段不加）。
            if para_index + 1 < self.para_total && self.cfg.paragraph_spacing > 0.0 {
                if let Some(Flat::Text { height, .. }) = self.rows.last_mut() {
                    *height += self.cfg.paragraph_spacing;
                }
            }
            self.para_start_units += para_len_units + 1;
            self.next_byte = if has_newline { p_end + 1 } else { text.len() };
            para_index += 1;
            self.para_index = para_index;
            if t0.elapsed() >= budget {
                break;
            }
        }
        if self.next_byte >= bytes.len() {
            if !self.images_inserted {
                self.insert_images();
                self.images_inserted = true;
            }
            self.done = true;
        }
        self.done
    }

    /// 把一段（已经 strip 过的 display）整形为若干 TextRow 行并追加。
    fn shape_one(
        &mut self,
        ctx: &Context,
        _para: &str,
        display: &str,
        boundary: &[usize],
        para_index: usize,
        para_len_units: usize,
    ) {
        let _ = para_index;
        let cfg = &self.cfg;
        let para_start_units = self.para_start_units;
        let usable_w = cfg.usable_width();
        let line_px = cfg.line_px();
        let is_chapter_start = self.chapter_starts.binary_search(&para_start_units).is_ok();
        let para_fmt = if is_chapter_start {
            cfg.heading_text_format(Color32::WHITE)
        } else {
            cfg.text_format(Color32::WHITE)
        };
        let total_chars = display.chars().count();
        // 渐进重排与同步排版一致：章节标题不做首行缩进。
        let indent = if !is_chapter_start && cfg.first_line_indent > 0.0 {
            cfg.first_line_indent.min((usable_w - cfg.font_size).max(0.0))
        } else {
            0.0
        };
        let mut shaped: Vec<(usize, usize, f32)> = Vec::new();
        let mut consumed_chars = 0usize;
        if indent > 0.0 {
            let first_w = (usable_w - indent).max(cfg.font_size);
            let mut job = LayoutJob::default();
            job.wrap.max_width = first_w;
            job.append(display, 0.0, para_fmt.clone());
            let galley = ctx.fonts(|f| f.layout_job(job));
            if let Some(row) = galley.rows.first() {
                let rc = row.char_count_including_newline().min(total_chars);
                if rc > 0 {
                    let mut h = row.height();
                    if h <= 0.0 {
                        h = line_px;
                    }
                    shaped.push((0, rc, h));
                    consumed_chars = rc;
                }
            }
        }
        if consumed_chars == 0 {
            let mut job = LayoutJob::default();
            job.wrap.max_width = usable_w;
            job.append(display, 0.0, para_fmt.clone());
            let galley = ctx.fonts(|f| f.layout_job(job));
            let mut cursor = 0usize;
            for row in &galley.rows {
                let rc = row.char_count_including_newline();
                let mut h = row.height();
                if h <= 0.0 {
                    h = line_px;
                }
                shaped.push((cursor, cursor + rc, h));
                cursor += rc;
            }
        } else if consumed_chars < total_chars {
            let byte_idx = display
                .char_indices()
                .nth(consumed_chars)
                .map(|(i, _)| i)
                .unwrap_or(display.len());
            let mut job = LayoutJob::default();
            job.wrap.max_width = usable_w;
            job.append(&display[byte_idx..], 0.0, para_fmt.clone());
            let galley = ctx.fonts(|f| f.layout_job(job));
            let mut cursor = consumed_chars;
            for row in &galley.rows {
                let rc = row.char_count_including_newline();
                let mut h = row.height();
                if h <= 0.0 {
                    h = line_px;
                }
                shaped.push((cursor, cursor + rc, h));
                cursor += rc;
            }
        }
        for (row_index, (start_char, end_char, row_h)) in shaped.into_iter().enumerate() {
            let start_u = boundary.get(start_char).copied().unwrap_or(para_len_units);
            let end_u = boundary.get(end_char).copied().unwrap_or(para_len_units);
            self.rows.push(Flat::Text {
                start: para_start_units + start_u,
                end: para_start_units + end_u,
                height: row_h,
                chapter_start: row_index == 0 && is_chapter_start,
                indent: if row_index == 0 { indent } else { 0.0 },
                heading: is_chapter_start,
            });
        }
    }

    fn insert_images(&mut self) {
        if self.images.is_empty() {
            return;
        }
        let cfg = &self.cfg;
        let mut specs: Vec<&ImageSpec> = self.images.iter().collect();
        specs.sort_by_key(|s| s.text_offset);
        for spec in specs {
            let (w, h) = image_dims(cfg, spec);
            let mut pos = self.rows.len();
            for (i, r) in self.rows.iter().enumerate() {
                if r.start() >= spec.text_offset {
                    pos = i;
                    break;
                }
            }
            self.rows.insert(
                pos,
                Flat::Image {
                    image_index: spec.index,
                    width: w,
                    height: h,
                    text_offset: spec.text_offset,
                },
            );
        }
    }

    /// 全排完后的结果（与 `layout_flat` 的返回值逐字段一致）。
    pub fn finish(self) -> Vec<Flat> {
        self.rows
    }
}

/// 生成整本书的扁平渲染元素（滚动模式使用，不分页）。
pub fn layout_all(
    ctx: &Context,
    text: &str,
    cfg: &PageConfig,
    chapter_starts: &[usize],
    images: &[ImageSpec],
) -> Vec<PageElement> {
    layout_flat(ctx, text, cfg, chapter_starts, images)
        .into_iter()
        .map(|f| match f {
            Flat::Text {
                start, end, height, indent, heading, ..
            } => PageElement::TextRow {
                start,
                end,
                height,
                indent,
                heading,
            },
            Flat::Image {
                image_index,
                width,
                height,
                ..
            } => PageElement::ImageBlock {
                image_index,
                width,
                height,
            },
        })
        .collect()
}

/// 对全文做「元素序列」分页，返回页列表（每页含文本行与图片块，且图片块不可拆分）。
pub fn paginate_measured_blocks(
    ctx: &Context,
    text: &str,
    cfg: &PageConfig,
    chapter_starts: &[usize],
    images: &[ImageSpec],
) -> Vec<PageLayout> {
    let total_units = text.encode_utf16().count();
    if total_units == 0 {
        return Vec::new();
    }
    let flat = layout_flat(ctx, text, cfg, chapter_starts, images);
    let usable_h = cfg.usable_height();
    let line_px = cfg.line_px();

    let mut pages: Vec<PageLayout> = Vec::new();
    let mut cur: Vec<PageElement> = Vec::new();
    let mut cur_start: usize = 0;
    let mut used_h: f32 = 0.0;
    let mut has_content = false;

    let n = flat.len();
    for i in 0..n {
        match &flat[i] {
            Flat::Text {
                start,
                end,
                height,
                chapter_start,
                indent,
                heading,
            } => {
                // 章节起始 / 超出可用高度：在行首另起一页（行尾切分，不劈开行）。
                let need_break = has_content
                    && (*chapter_start || used_h + *height > usable_h + 0.5);
                if need_break {
                    pages.push(PageLayout {
                        start: cur_start,
                        end: *start,
                        elements: std::mem::take(&mut cur),
                    });
                    cur_start = *start;
                    used_h = 0.0;
                    has_content = false;
                }
                if !has_content {
                    has_content = true;
                }
                cur.push(PageElement::TextRow {
                    start: *start,
                    end: *end,
                    height: *height,
                    indent: *indent,
                    heading: *heading,
                });
                used_h += *height;
            }
            Flat::Image {
                image_index,
                width,
                height,
                text_offset,
            } => {
                // 图片块不可分割：放不下（+ 至少一行文本）且其后还有文本时，整块推到下一页开头。
                let has_text_after = flat[i + 1..]
                    .iter()
                    .any(|f| matches!(f, Flat::Text { .. }));
                let need_break =
                    has_content && has_text_after && used_h + *height + line_px > usable_h + 0.5;
                if need_break {
                    pages.push(PageLayout {
                        start: cur_start,
                        end: *text_offset,
                        elements: std::mem::take(&mut cur),
                    });
                    cur_start = *text_offset;
                    used_h = 0.0;
                }
                cur.push(PageElement::ImageBlock {
                    image_index: *image_index,
                    width: *width,
                    height: *height,
                });
                used_h += *height;
                has_content = true;
            }
        }
    }

    if has_content || !cur.is_empty() {
        pages.push(PageLayout {
            start: cur_start,
            end: total_units,
            elements: cur,
        });
    }

    normalize_layouts(pages, total_units)
}

/// 一次排版同时产出「滚动渲染元素」与「分页页边界」。
///
/// 阅读页的滚动渲染与翻页键的页边界共用同一份 [`layout_flat`] 结果，
/// 不再把整本书的段落测量跑两遍（旧实现 ensure_measured + ensure_scroll_layout
/// 各自 layout_flat 一次）。返回：
/// - `elements`：整本扁平元素序列（滚动渲染用，行高/图片尺寸与分页共用）；
/// - `pages`：连续的 `(start, end)` UTF-16 页区间（由同一批元素按 `usable_h`
///   切页得到，与 [`layout_all`] 的元素序列一致）。
pub struct DocumentLayout {
    pub elements: Vec<PageElement>,
    pub pages: Vec<(usize, usize)>,
}

pub fn layout_document(
    ctx: &Context,
    text: &str,
    cfg: &PageConfig,
    usable_h: f32,
    chapter_starts: &[usize],
    images: &[ImageSpec],
) -> DocumentLayout {
    let total_units = text.encode_utf16().count();
    if total_units == 0 {
        return DocumentLayout {
            elements: Vec::new(),
            pages: Vec::new(),
        };
    }
    let flat = layout_flat(ctx, text, cfg, chapter_starts, images);
    partition_flat(flat, total_units, usable_h, cfg.line_px())
}

/// 把已整形好的扁平元素切成页并转成 `PageElement`（`layout_document` 的后半段）。
///
/// 单独暴露出来给时间片 `ProgressiveFlat` 完成后用——两者产出同一 `DocumentLayout`。
pub fn partition_flat(
    flat: Vec<Flat>,
    total_units: usize,
    usable_h: f32,
    line_px: f32,
) -> DocumentLayout {
    if total_units == 0 {
        return DocumentLayout {
            elements: Vec::new(),
            pages: Vec::new(),
        };
    }
    let usable_h = usable_h.max(40.0);

    // ---- 分页：与 paginate_measured_blocks 相同的切页规则（只记录区间）----
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut cur_start: usize = 0;
    let mut used_h: f32 = 0.0;
    let mut has_content = false;
    let n = flat.len();
    // 后缀是否还有文本（图片块不可分割规则用），一次从后往前扫描。
    let mut has_text_after = vec![false; n + 1];
    for i in (0..n).rev() {
        has_text_after[i] = has_text_after[i + 1] || matches!(flat[i], Flat::Text { .. });
    }
    for i in 0..n {
        match &flat[i] {
            Flat::Text {
                start,
                height,
                chapter_start,
                ..
            } => {
                let need_break = has_content
                    && (*chapter_start || used_h + *height > usable_h + 0.5);
                if need_break {
                    ranges.push((cur_start, *start));
                    cur_start = *start;
                    used_h = 0.0;
                }
                has_content = true;
                used_h += *height;
            }
            Flat::Image {
                height,
                text_offset,
                ..
            } => {
                let need_break =
                    has_content && has_text_after[i + 1] && used_h + *height + line_px > usable_h + 0.5;
                if need_break {
                    ranges.push((cur_start, *text_offset));
                    cur_start = *text_offset;
                    used_h = 0.0;
                }
                used_h += *height;
                has_content = true;
            }
        }
    }
    if has_content {
        ranges.push((cur_start, total_units));
    }
    let pages = normalize_ranges(ranges, total_units);

    let elements = flat
        .into_iter()
        .map(|f| match f {
            Flat::Text {
                start, end, height, indent, heading, ..
            } => PageElement::TextRow {
                start,
                end,
                height,
                indent,
                heading,
            },
            Flat::Image {
                image_index,
                width,
                height,
                ..
            } => PageElement::ImageBlock {
                image_index,
                width,
                height,
            },
        })
        .collect();
    DocumentLayout { elements, pages }
}

/// 与 [`normalize_layouts`] 相同的区间修复规则，但只处理 `(start, end)`。
fn normalize_ranges(mut pages: Vec<(usize, usize)>, total: usize) -> Vec<(usize, usize)> {
    if total == 0 {
        return Vec::new();
    }
    if pages.is_empty() {
        return vec![(0, total)];
    }
    pages.sort_by_key(|p| p.0);
    pages[0].0 = 0;
    let mut prev_end = 0usize;
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(pages.len());
    for mut p in pages {
        p.0 = prev_end.min(total);
        p.1 = p.1.min(total);
        if p.1 <= p.0 {
            p.1 = (p.0 + 1).min(total);
        }
        if p.1 < p.0 {
            p.1 = p.0;
        }
        prev_end = p.1;
        out.push(p);
    }
    if let Some(last) = out.last_mut() {
        if last.1 < total {
            last.1 = total;
        }
    }
    out
}

/// 用已排好的扁平元素 + 新的可用高度重新分页（不重新排版文字）。
///
/// 仅窗口高度变化时使用：文字行/图片尺寸不变，只是每页能容纳的行数变了。
/// `image_text_offsets[i]` 是第 i 张插图在原全文中的 UTF-16 偏移（与
/// [`ImageSpec::text_offset`] 一致），用于图片块切页时的页边界。
pub fn paginate_elements(
    elements: &[PageElement],
    total_units: usize,
    usable_h: f32,
    line_px: f32,
    chapter_starts: &[usize],
    image_text_offsets: &[usize],
) -> Vec<(usize, usize)> {
    if total_units == 0 {
        return Vec::new();
    }
    let usable_h = usable_h.max(40.0);
    let n = elements.len();
    let mut has_text_after = vec![false; n + 1];
    for i in (0..n).rev() {
        has_text_after[i] =
            has_text_after[i + 1] || matches!(elements[i], PageElement::TextRow { .. });
    }
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut cur_start: usize = 0;
    let mut used_h: f32 = 0.0;
    let mut has_content = false;
    for i in 0..n {
        match &elements[i] {
            PageElement::TextRow {
                start, height, ..
            } => {
                let chapter_start = chapter_starts.binary_search(start).is_ok();
                let need_break =
                    has_content && (chapter_start || used_h + *height > usable_h + 0.5);
                if need_break {
                    ranges.push((cur_start, *start));
                    cur_start = *start;
                    used_h = 0.0;
                }
                has_content = true;
                used_h += *height;
            }
            PageElement::ImageBlock {
                image_index,
                height,
                ..
            } => {
                let text_offset = image_text_offsets
                    .get(*image_index)
                    .copied()
                    .unwrap_or(cur_start)
                    .min(total_units);
                let need_break = has_content
                    && has_text_after[i + 1]
                    && used_h + *height + line_px > usable_h + 0.5;
                if need_break {
                    ranges.push((cur_start, text_offset));
                    cur_start = text_offset;
                    used_h = 0.0;
                }
                used_h += *height;
                has_content = true;
            }
        }
    }
    if has_content {
        ranges.push((cur_start, total_units));
    }
    normalize_ranges(ranges, total_units)
}

/// 修复页区间：保证从 0 开始、首尾相接、非空、覆盖全文；元素随页保留。
fn normalize_layouts(mut pages: Vec<PageLayout>, total: usize) -> Vec<PageLayout> {
    if total == 0 {
        return Vec::new();
    }
    if pages.is_empty() {
        return vec![PageLayout {
            start: 0,
            end: total,
            elements: Vec::new(),
        }];
    }
    pages.sort_by_key(|p| p.start);
    pages[0].start = 0;
    let mut prev_end = 0usize;
    let mut out: Vec<PageLayout> = Vec::with_capacity(pages.len());
    for mut p in pages {
        p.start = prev_end.min(total);
        p.end = p.end.min(total);
        if p.end <= p.start {
            // 理论上不会发生（图片块不会单独占满整页）；兜底给 1 个码元避免空页。
            p.end = (p.start + 1).min(total);
        }
        if p.end < p.start {
            p.end = p.start;
        }
        prev_end = p.end;
        out.push(p);
    }
    if let Some(last) = out.last_mut() {
        if last.end < total {
            last.end = total;
        }
    }
    out
}

/// 对一段文本做真实字体测量的行粒度分页（仅文本，无图片）。
///
/// - `chapter_starts`：章节起始的 UTF-16 偏移（标题段落开头会强制另起一页）。
/// - 返回：连续的 `(start, end)` UTF-16 码元区间，覆盖 `[0, text_utf16_len]`。
pub fn paginate_measured(
    ctx: &Context,
    text: &str,
    cfg: &PageConfig,
    chapter_starts: &[usize],
) -> Vec<(usize, usize)> {
    paginate_measured_blocks(ctx, text, cfg, chapter_starts, &[])
        .into_iter()
        .map(|p| (p.start, p.end))
        .collect()
}

/// 找到 `locator` 所在页的索引（`pages` 为连续区间）。
pub fn page_index_for_locator(pages: &[(usize, usize)], locator: usize) -> usize {
    if pages.is_empty() {
        return 0;
    }
    let mut idx = 0usize;
    for (i, &(s, e)) in pages.iter().enumerate() {
        if locator >= s {
            idx = i;
        }
        if locator < e {
            return i;
        }
    }
    idx.min(pages.len() - 1)
}

/// 把文本里的插图占位符 `\u{FFFC}` 去掉后测得的可见宽度。
/// 用于验证「占位符不产生额外可见字符宽度」。
pub fn visible_text_width(ctx: &Context, cfg: &PageConfig, s: &str) -> f32 {
    let stripped: String = s.chars().filter(|c| *c != '\u{FFFC}').collect();
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.append(&stripped, 0.0, cfg.text_format(Color32::WHITE));
    let galley = ctx.fonts(|f| f.layout_job(job));
    galley.size().x
}

/// 无头环境辅助：创建一个已初始化字体的 `egui::Context`（首次 `run` 后字体可用）。
pub fn headless_context() -> Context {
    let ctx = Context::default();
    let _ = ctx.run(Default::default(), |_ctx| {});
    ctx
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{FontData, FontDefinitions, FontFamily};

    fn ctx_with_cjk() -> Context {
        let ctx = Context::default();
        let mut defs = FontDefinitions::default();
        for path in [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                defs.font_data
                    .insert("cjk".to_owned(), FontData::from_owned(bytes));
                defs.families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "cjk".to_owned());
                break;
            }
        }
        ctx.set_fonts(defs);
        let _ = ctx.run(Default::default(), |_| {});
        ctx
    }

    fn cfg() -> PageConfig {
        PageConfig {
            page_width: 600.0,
            page_height: 480.0,
            font_size: 18.0,
            line_height: 1.6,
            paragraph_spacing: 6.0,
            first_line_indent: 36.0,
            padding_left: 32.0,
            padding_right: 32.0,
            padding_top: 24.0,
            padding_bottom: 24.0,
            letter_spacing: 0.0,
        }
    }

    fn assert_well_formed(text: &str, pages: &[(usize, usize)]) {
        let total = text.encode_utf16().count();
        assert!(!pages.is_empty());
        assert_eq!(pages.first().unwrap().0, 0);
        assert_eq!(pages.last().unwrap().1, total);
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut prev = 0usize;
        for &(s, e) in pages {
            assert_eq!(s, prev, "页必须连续");
            assert!(e > s, "页必须非空");
            // 边界必须是合法字符边界（不劈开 surrogate）。
            assert!(String::from_utf16(&units[..s]).is_ok(), "起点劈开 surrogate: {s}");
            assert!(String::from_utf16(&units[..e]).is_ok(), "终点劈开 surrogate: {e}");
            prev = e;
        }
    }

    #[test]
    fn measured_pagination_is_line_granular_and_well_formed() {
        let ctx = ctx_with_cjk();
        let mut text = String::new();
        for i in 0..40 {
            text.push_str(&format!("第{}章\n", i + 1));
            for _ in 0..20 {
                text.push_str("夜色像一块温润的墨玉，缓缓铺在城市上空，读者的手指停在屏幕边缘，翻过薄薄的一页。\n");
            }
        }
        let pages = paginate_measured(&ctx, &text, &cfg(), &[]);
        assert_well_formed(&text, &pages);
        assert!(pages.len() > 10, "长文应分多页，实得 {}", pages.len());
        // 每页不应过长：页内 UTF-16 码元受页高约束。
        let total = text.encode_utf16().count();
        let avg = total / pages.len();
        assert!(avg > 10, "每页平均码元数过少: {avg}");
    }

    #[test]
    fn chapter_start_forces_page_break() {
        let ctx = ctx_with_cjk();
        // 两章，中间章节起始必须新起一页。
        let ch1 = "第一章 开始\n".to_string() + &"第一段内容。".repeat(200) + "\n";
        let ch1_len = ch1.encode_utf16().count();
        let text = format!("{ch1}第二章 再会\n{}\n", "第二段内容。".repeat(200));
        let chapter_starts = vec![0usize, ch1_len];
        let pages = paginate_measured(&ctx, &text, &cfg(), &chapter_starts);
        assert_well_formed(&text, &pages);

        // 必须存在某页恰好以第二章起点开始。
        assert!(
            pages.iter().any(|&(s, _)| s == ch1_len),
            "章节起始应成为页边界；pages={pages:?}, ch1_len={ch1_len}"
        );
    }

    #[test]
    fn emoji_never_split() {
        let ctx = ctx_with_cjk();
        let text = "😀".repeat(500);
        let pages = paginate_measured(&ctx, &text, &cfg(), &[]);
        assert_well_formed(&text, &pages);
    }

    #[test]
    fn empty_text_yields_no_pages() {
        let ctx = ctx_with_cjk();
        assert!(paginate_measured(&ctx, "", &cfg(), &[]).is_empty());
    }

    #[test]
    fn page_index_lookup() {
        let pages = vec![(0, 10), (10, 20), (20, 30)];
        assert_eq!(page_index_for_locator(&pages, 0), 0);
        assert_eq!(page_index_for_locator(&pages, 9), 0);
        assert_eq!(page_index_for_locator(&pages, 10), 1);
        assert_eq!(page_index_for_locator(&pages, 25), 2);
        assert_eq!(page_index_for_locator(&pages, 999), 2);
    }

    #[test]
    fn placeholder_has_zero_visible_width() {
        let ctx = ctx_with_cjk();
        let cfg = cfg();
        let plain = visible_text_width(&ctx, &cfg, "AB");
        let with_ph = visible_text_width(&ctx, &cfg, "A\u{FFFC}B");
        assert!(
            (plain - with_ph).abs() < 0.01,
            "占位符不应产生额外可见宽度: plain={plain}, with={with_ph}"
        );
    }

    /// 单次排版同时产出元素与页边界，且与旧的分页函数结果一致；
    /// 复用元素按新高度重新切页（窗口高度变化）也必须得到同样的旧高度页。
    #[test]
    fn layout_document_single_pass_matches_paginate_measured() {
        let ctx = ctx_with_cjk();
        let mut text = String::new();
        for i in 0..12 {
            text.push_str(&format!("第{}章 标题\n", i + 1));
            for _ in 0..15 {
                text.push_str("夜色像一块温润的墨玉，缓缓铺在城市上空，读者的手指停在屏幕边缘，翻过薄薄的一页。\n");
            }
        }
        let c = cfg();
        let total = text.encode_utf16().count();
        // 用真实目录起点做 chapter_starts。
        let starts: Vec<usize> = text
            .match_indices("第")
            .map(|(byte_idx, _)| text[..byte_idx].encode_utf16().count())
            .collect();

        let doc = layout_document(&ctx, &text, &c, c.usable_height(), &starts, &[]);
        assert!(!doc.elements.is_empty());
        assert_well_formed(&text, &doc.pages);

        let old_pages = paginate_measured(&ctx, &text, &c, &starts);
        assert_eq!(doc.pages, old_pages, "合并排版的分页应与旧路径一致");

        // 用已排好的元素、同一高度重新分页：必须复现同样的页边界。
        let again = paginate_elements(
            &doc.elements,
            total,
            c.usable_height(),
            c.line_px(),
            &starts,
            &[],
        );
        assert_eq!(again, old_pages, "paginate_elements 应与 layout_document 一致");

        // 高度变小（窗口变矮）：仍须合法覆盖全文，且页数增多。
        let shorter = paginate_elements(&doc.elements, total, 200.0, c.line_px(), &starts, &[]);
        assert_well_formed(&text, &shorter);
        assert!(shorter.len() > old_pages.len(), "可用高度变小应分更多页");
    }

    #[test]
    fn first_line_indent_only_offsets_first_row_of_each_paragraph() {
        let ctx = ctx_with_cjk();
        let mut c = cfg();
        c.page_height = 10_000.0;
        c.first_line_indent = 36.0;
        let text = format!("{}\n{}\n{}", "天地玄黄宇宙洪荒".repeat(16), "日月盈昃辰宿列张".repeat(8), "寒来暑往秋收冬藏".repeat(5));
        let elems = layout_all(&ctx, &text, &c, &[], &[]);
        let rows: Vec<(usize, f32)> = elems
            .iter()
            .filter_map(|e| match e {
                PageElement::TextRow { start, indent, .. } => Some((*start, *indent)),
                _ => None,
            })
            .collect();
        assert!(rows.len() > 6, "paragraphs must wrap to multiple rows");
        let first: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, (_, indent))| *indent > 0.5)
            .map(|(i, _)| i)
            .collect();
        let p1_rows = rows.iter().filter(|(start, _)| *start < 129).count();
        let p2_rows = rows.iter().filter(|(start, _)| (129..194).contains(start)).count();
        assert!(p1_rows > 1 && p2_rows > 1);
        assert_eq!(first, vec![0, p1_rows, p1_rows + p2_rows], "each paragraph has exactly one indented first row");
        assert_eq!(rows[0].1, 36.0);
        assert_eq!(rows[1].1, 0.0, "wrapped continuation rows are flush left");
        assert!(rows[first[1]].1 > 0.0);
        // The paragraph must start its first line in the original UTF-16 buffer, not at
        // a synthetic whitespace glyph: start offsets stay 0 / 136 / 200.
        assert_eq!(rows[0].0, 0);
        assert_eq!(rows[first[1]].0, 129);
        assert_eq!(rows[first[2]].0, 194);
    }

    /// 时间片 `ProgressiveFlat` 与同步 `layout_flat` 必须产出逐字段相同的元素序列
    /// （同一段算法，一 slice 一 slice 地跑完拼起来）。
    #[test]
    fn progressive_flat_matches_layout_flat() {
        let ctx = ctx_with_cjk();
        let mut text = String::new();
        for i in 0..20 {
            text.push_str(&format!("第{}章 标题\n", i + 1));
            for _ in 0..6 {
                text.push_str("夜色像一块温润的墨玉，缓缓铺在城市上空，读者的手指停在屏幕边缘，翻过薄薄的一页。\n");
            }
        }
        let cfg = cfg();
        let chapter_starts: Vec<usize> = Vec::new();
        let images: Vec<ImageSpec> = Vec::new();
        let direct = layout_flat(&ctx, &text, &cfg, &chapter_starts, &images);
        let arc = std::sync::Arc::new(text.clone());
        let mut prog = ProgressiveFlat::new(arc, &cfg, &chapter_starts, &images);
        let tiny = std::time::Duration::from_micros(50);
        let mut guard = 0;
        while !prog.step(&ctx, tiny) {
            guard += 1;
            assert!(guard < 100000, "progressive step never finishes");
        }
        let got = prog.finish();
        assert_eq!(got.len(), direct.len(), "element count must match");
        for (a, b) in direct.iter().zip(got.iter()) {
            match (a, b) {
                (
                    Flat::Text { start: s1, end: e1, height: h1, chapter_start: c1, indent: i1, heading: g1 },
                    Flat::Text { start: s2, end: e2, height: h2, chapter_start: c2, indent: i2, heading: g2 },
                ) => {
                    assert_eq!((s1, e1, c1, g1), (s2, e2, c2, g2));
                    assert!((h1 - h2).abs() < 0.01);
                    assert!((i1 - i2).abs() < 0.01);
                }
                _ => assert!(false, "element kind mismatch"),
            }
        }
    }

    #[test]
    fn chapter_headings_are_body_plus_two_and_unindented() {
        let ctx = ctx_with_cjk();
        let cfg = cfg();
        assert_eq!(cfg.heading_font_px(), cfg.font_size + 2.0);
        let text = "第一章 标题\n正文第一段需要首行缩进。\n";
        let rows = layout_flat(&ctx, text, &cfg, &[0], &[]);
        let heading = rows
            .iter()
            .find_map(|r| match r {
                Flat::Text { heading: true, indent, .. } => Some(*indent),
                _ => None,
            })
            .expect("章标题行存在");
        assert_eq!(heading, 0.0, "标题不做首行缩进");
        let body_indent = rows
            .iter()
            .find_map(|r| match r {
                Flat::Text { heading: false, indent, .. } => Some(*indent),
                _ => None,
            })
            .expect("正文行存在");
        assert_eq!(body_indent, cfg.first_line_indent);
    }
}
