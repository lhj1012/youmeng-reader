//! 真实字体测量的行粒度分页（app 层，依赖 egui 文本布局）。
//!
//! 思路：把正文按 `\n` 拆成段落，逐段用 `egui` 的 `Fonts::layout_job` 生成
//! [`Galley`]；`galley.rows` 给出每一行（软换行 + 硬换行）的行高与字符覆盖范围。
//! 再把行按“可用高度”贪心装进页面，**页边界永远落在行尾**，因此：
//! - 不会劈开 surrogate pair（行边界必为字符边界）；
//! - 章节起始（标题段落首行）是强制分页点，保证“章节起始是合法分页点”。
//!
//! 与 Flutter 端 `paged_layout_engine` 语义一致：返回每页的 **UTF-16 码元区间** `(start, end)`。
//!
//! > 无 GUI 环境也可用：`egui::Context` 的字体在首次 `run()` 后即为纯 CPU 布局可用。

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
            first_line_indent: prefs.first_line_indent.max(0.0),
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

    pub fn usable_width(&self) -> f32 {
        (self.page_width - self.padding_left - self.padding_right).max(40.0)
    }

    pub fn usable_height(&self) -> f32 {
        (self.page_height - self.padding_top - self.padding_bottom).max(40.0)
    }

    fn line_px(&self) -> f32 {
        (self.font_size * self.line_height).max(1.0)
    }
}

/// 测一个空格在该字号下的宽度（用于把“首行缩进像素”换算成空格数）。
fn space_width(ctx: &Context, font: &FontId, line_px: f32) -> f32 {
    let mut job = LayoutJob::default();
    job.append(
        " ",
        0.0,
        TextFormat {
            font_id: font.clone(),
            color: Color32::WHITE,
            line_height: Some(line_px),
            ..Default::default()
        },
    );
    let galley = ctx.fonts(|f| f.layout_job(job));
    galley
        .rows
        .first()
        .and_then(|r| r.glyphs.first())
        .map(|g| g.advance_width)
        .filter(|w| *w > 0.0)
        .unwrap_or((font.size * 0.5).max(1.0))
}

/// 对一段文本做真实字体测量的行粒度分页。
///
/// - `chapter_starts`：章节起始的 UTF-16 偏移（标题段落开头会强制另起一页）。
/// - 返回：连续的 `(start, end)` UTF-16 码元区间，覆盖 `[0, text_utf16_len]`。
pub fn paginate_measured(
    ctx: &Context,
    text: &str,
    cfg: &PageConfig,
    chapter_starts: &[usize],
) -> Vec<(usize, usize)> {
    let total_units = text.encode_utf16().count();
    if total_units == 0 {
        return Vec::new();
    }
    let usable_h = cfg.usable_height();
    let usable_w = cfg.usable_width();
    let line_px = cfg.line_px();
    let font = FontId::proportional(cfg.font_size);

    // 首行缩进 -> 空格数（及对应 UTF-16 码元数，1 空格 = 1 码元）。
    let indent_spaces = if cfg.first_line_indent > 0.0 {
        let sw = space_width(ctx, &font, line_px);
        (cfg.first_line_indent / sw).round().max(0.0) as usize
    } else {
        0
    };
    let indent_pad: String = " ".repeat(indent_spaces);

    let mut pages: Vec<(usize, usize)> = Vec::new();
    let mut page_start: usize = 0;
    let mut used_h: f32 = 0.0;
    let mut has_row_in_page = false;

    // 把当前页从 page_start 封存到 `end`（内联在下方各分页点处完成）。

    let mut para_start_units = 0usize; // 当前段落起始的 UTF-16 偏移
    let separator = "\n";
    let mut para_iter = text.split(separator).peekable();
    let mut para_index = 0usize;

    while let Some(p) = para_iter.next() {
        let is_last = para_iter.peek().is_none();
        let para_len_units = p.encode_utf16().count();

        // 构造该段落的 layout 文本（首行加缩进空格）。
        let display = if p.is_empty() {
            String::new()
        } else if indent_spaces > 0 {
            format!("{indent_pad}{p}")
        } else {
            p.to_string()
        };

        let mut job = LayoutJob::default();
        job.wrap.max_width = usable_w;
        job.append(&display, 0.0, cfg.text_format(Color32::WHITE));
        let galley = ctx.fonts(|f| f.layout_job(job));

        // display 字符索引 -> UTF-16 偏移前缀表。
        let mut char_units: Vec<usize> = Vec::with_capacity(display.chars().count() + 1);
        let mut acc = 0usize;
        for c in display.chars() {
            char_units.push(acc);
            acc += c.len_utf16();
        }
        char_units.push(acc);

        let is_chapter_start = chapter_starts.contains(&para_start_units);
        let mut char_cursor = 0usize;
        let mut first_row_of_para = true;

        for row in &galley.rows {
            let rc = row.char_count_including_newline();
            let start_char = char_cursor;
            let end_char = char_cursor + rc;
            char_cursor = end_char;

            let start_u = char_units[start_char];
            let end_u = char_units[end_char];
            let orig_start = start_u.saturating_sub(indent_spaces).min(para_len_units);
            let orig_end = end_u.saturating_sub(indent_spaces).min(para_len_units);
            let global_start = para_start_units + orig_start;
            let global_end = para_start_units + orig_end;

            let row_h = {
                let h = row.height();
                if h > 0.0 {
                    h
                } else {
                    line_px
                }
            };

            // 章节起始：标题段落首行强制另起一页。
            if first_row_of_para && is_chapter_start && has_row_in_page {
                if global_start > page_start {
                    pages.push((page_start, global_start));
                    page_start = global_start;
                }
                used_h = 0.0;
                has_row_in_page = false;
            }

            // 超过可用高度：在行首另起一页（行尾切分，不劈开行）。
            if has_row_in_page && used_h + row_h > usable_h + 0.5 {
                if global_start > page_start {
                    pages.push((page_start, global_start));
                    page_start = global_start;
                }
                used_h = 0.0;
                has_row_in_page = false;
            }

            if !has_row_in_page {
                page_start = global_start;
                has_row_in_page = true;
            }
            used_h += row_h;
            first_row_of_para = false;
            let _ = global_end;
        }

        // 段间距（除最后一段）。
        if !is_last {
            used_h += cfg.paragraph_spacing;
        }

        // 段落起始偏移前进：段落 UTF-16 长度 + 一个 '\n'。
        para_start_units += para_len_units + 1;
        para_index += 1;
        let _ = para_index;
    }

    // 收尾：最后一页延伸到全文末尾。
    if total_units > page_start {
        pages.push((page_start, total_units));
    } else if pages.is_empty() {
        pages.push((0, total_units));
    } else if let Some(last) = pages.last_mut() {
        if last.1 < total_units {
            last.1 = total_units;
        }
    }

    normalize_pages(pages, total_units)
}

/// 修复页区间：保证从 0 开始、首尾相接、非空、覆盖全文。
fn normalize_pages(mut pages: Vec<(usize, usize)>, total: usize) -> Vec<(usize, usize)> {
    if total == 0 {
        return Vec::new();
    }
    if pages.is_empty() {
        return vec![(0, total)];
    }
    pages.sort_by_key(|p| p.0);
    // 强制首页从 0 开始。
    pages[0].0 = 0;
    // 强制连续、非空。
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(pages.len());
    for (s, e) in pages {
        let start = match out.last() {
            Some(&(_, prev_e)) => prev_e.max(s.min(total)),
            None => 0,
        };
        let end = e.min(total);
        if end > start {
            if let Some(last) = out.last_mut() {
                if last.1 < start {
                    last.1 = start;
                }
            }
            out.push((start, end));
        }
    }
    // 覆盖到全文末尾。
    if let Some(last) = out.last_mut() {
        if last.1 < total {
            last.1 = total;
        }
    }
    if out.is_empty() {
        out.push((0, total));
    }
    out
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
}
