//! EPUB 导入（尽力完成项）：`zip` 解容器 → `META-INF/container.xml` → OPF →
//! spine/manifest → 逐 XHTML 抽正文文本 + styleRuns(bold/italic/heading) + 图片引用；
//! 各 spine 文本以 `\n\n` 拼接为 normalized text；章节来自 nav（EPUB3）或 NCX（EPUB2），
//! 无目次时回退到文档内 `<h1>..<h6>` 标题。产物落盘 `books/epub/<contentHash>/`。
//!
//! 这是一个 **功能性最小实现**：不做完整 CSS 排版、不还原复杂结构，
//! 但足以把 EPUB 的阅读顺序、正文、章节目录和图片引用稳定抽出来。

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use super::txt::{normalize_newlines, ImportError, Result};

/// 一条章节目录项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpubChapter {
    pub title: String,
    pub start_char_offset: usize,
    pub level: i64,
}

/// 一段样式区间（UTF-16 码元偏移，覆盖 `[start, end)`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpubStyleRun {
    pub start_char_offset: usize,
    pub end_char_offset: usize,
    pub bold: bool,
    pub italic: bool,
    /// 标题级别（`Some(n)` 表示 h1..h6）；正文为 `None`。
    pub heading: Option<u8>,
}

/// 一处图片引用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpubImageRef {
    /// 所在章节文档在 zip 内的路径。
    pub chapter_path: String,
    /// 原始 `src` 属性值。
    pub src: String,
    /// 解析到 zip 内的绝对路径。
    pub resolved_path: String,
    /// 该图片在规范化正文中的 UTF-16 码元偏移（对应一个 `\u{FFFC}` 占位符）。
    #[serde(default)]
    pub text_offset: usize,
    /// 落盘后的绝对路径（`books/epub/<hash>/images/<N>.<ext>`）；无二进制/解码失败为 `None`。
    #[serde(default)]
    pub storage_path: Option<String>,
}

/// `manifest.json` 内容。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EpubManifest {
    pub content_hash: String,
    pub normalized_hash: String,
    pub normalized_character_length: usize,
    pub title: String,
    pub author: Option<String>,
    pub spine_count: usize,
    pub chapter_count: usize,
    pub image_count: usize,
    pub style_run_count: usize,
    /// 落盘后的插图相对路径清单（`images/<N>.<ext>`），供核验资产完整性。
    #[serde(default)]
    pub image_files: Vec<String>,
    pub created_at_unix: u64,
}

/// 一次 EPUB 导入结果。
#[derive(Debug, Clone)]
pub struct EpubImport {
    pub content_hash: String,
    pub normalized_hash: String,
    pub normalized_character_length: usize,
    pub title: String,
    pub author: Option<String>,
    pub normalized_text: String,
    pub chapters: Vec<EpubChapter>,
    pub style_runs: Vec<EpubStyleRun>,
    pub images: Vec<EpubImageRef>,
    pub output_dir: PathBuf,
    pub manifest: EpubManifest,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

trait HasLocalName {
    fn ln(&self) -> Vec<u8>;
}
impl HasLocalName for BytesStart<'_> {
    fn ln(&self) -> Vec<u8> {
        self.local_name().as_ref().to_vec()
    }
}
impl HasLocalName for BytesEnd<'_> {
    fn ln(&self) -> Vec<u8> {
        self.local_name().as_ref().to_vec()
    }
}

#[allow(deprecated)]
fn attr_val(e: &BytesStart, key: &[u8]) -> Option<String> {
    for a in e.attributes() {
        if let Ok(a) = a {
            if a.key.as_ref() == key {
                return Some(a.unescape_value().map(|c| c.into_owned()).unwrap_or_default());
            }
        }
    }
    None
}

fn decode_text(t: &BytesText) -> String {
    let raw = t.decode().map(|c| c.into_owned()).unwrap_or_default();
    quick_xml::escape::unescape(&raw)
        .map(|c| c.into_owned())
        .unwrap_or(raw)
}

fn path_dir(p: &str) -> String {
    match p.rfind('/') {
        Some(i) => p[..i].to_string(),
        None => String::new(),
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h = (bytes[i + 1] as char).to_digit(16);
            let l = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (h, l) {
                out.push(((h * 16 + l) as u8) as char);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

/// 将 `href`（相对 `base_dir`）解析为 zip 内规范路径（去掉 `#fragment`）。
fn resolve_path(base_dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let href = percent_decode(href);
    let mut parts: Vec<&str> = Vec::new();
    if !href.starts_with('/') && !base_dir.is_empty() {
        for p in base_dir.split('/') {
            if !p.is_empty() {
                parts.push(p);
            }
        }
    }
    for seg in href.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn read_entry(archive: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Option<Vec<u8>> {
    let name = name.trim_start_matches('/');
    if let Ok(mut f) = archive.by_name(name) {
        let mut buf = Vec::new();
        if f.read_to_end(&mut buf).is_ok() {
            return Some(buf);
        }
    }
    // 大小写/前后缀兜底
    let target = name.to_ascii_lowercase();
    let names: Vec<String> = archive.file_names().map(|s| s.to_string()).collect();
    let found = names
        .into_iter()
        .find(|n| n.trim_start_matches('/').to_ascii_lowercase() == target)?;
    let mut f = archive.by_name(&found).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn bytes_to_string(bytes: &[u8]) -> String {
    // XHTML/XML 通常 UTF-8；对非 UTF-8 做一次 BOM/GB18030 兜底。
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let (cow, _) = encoding_rs::GB18030.decode_without_bom_handling(bytes);
    cow.into_owned()
}

/// 推断插图扩展名：优先原始路径后缀，其次按文件头魔数，最后 `bin`。
fn image_ext(resolved_path: &str, raw: &[u8]) -> String {
    if let Some(ext) = resolved_path.rsplit('.').next() {
        let e = ext.to_ascii_lowercase();
        if matches!(
            e.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "tif" | "tiff"
        ) {
            return e;
        }
    }
    if raw.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "png".to_string();
    }
    if raw.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "jpg".to_string();
    }
    if raw.starts_with(b"GIF8") {
        return "gif".to_string();
    }
    if raw.starts_with(b"RIFF") && raw.len() >= 12 && &raw[8..12] == b"WEBP" {
        return "webp".to_string();
    }
    "bin".to_string()
}

fn find_rootfile(xml: &str) -> Option<String> {
    let mut r = Reader::from_str(xml);
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if e.ln().as_slice() == b"rootfile" {
                    if let Some(p) = attr_val(&e, b"full-path") {
                        if !p.is_empty() {
                            return Some(p);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    None
}

#[derive(Debug, Default, Clone)]
struct OpfItem {
    id: String,
    href: String,
    media_type: String,
    properties: String,
}

#[derive(Debug, Default)]
struct Opf {
    title: Option<String>,
    author: Option<String>,
    items: Vec<OpfItem>,
    spine: Vec<String>,
    toc_id: Option<String>,
}

fn parse_opf(xml: &str) -> Opf {
    let mut opf = Opf::default();
    let mut r = Reader::from_str(xml);
    let mut in_metadata = false;
    let mut cur_tag: Vec<u8> = Vec::new();
    let mut text_buf = String::new();

    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = e.ln();
                match name.as_slice() {
                    b"metadata" => in_metadata = true,
                    b"item" => {
                        opf.items.push(OpfItem {
                            id: attr_val(&e, b"id").unwrap_or_default(),
                            href: attr_val(&e, b"href").unwrap_or_default(),
                            media_type: attr_val(&e, b"media-type").unwrap_or_default(),
                            properties: attr_val(&e, b"properties").unwrap_or_default(),
                        });
                    }
                    b"itemref" => {
                        if let Some(idref) = attr_val(&e, b"idref") {
                            opf.spine.push(idref);
                        }
                    }
                    b"spine" => {
                        opf.toc_id = attr_val(&e, b"toc");
                    }
                    b"title" if in_metadata => {
                        cur_tag = b"title".to_vec();
                        text_buf.clear();
                    }
                    b"creator" if in_metadata => {
                        cur_tag = b"creator".to_vec();
                        text_buf.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = e.ln();
                match name.as_slice() {
                    b"metadata" => in_metadata = false,
                    b"title" if !cur_tag.is_empty() && cur_tag == b"title" => {
                        let t = text_buf.trim().to_string();
                        if !t.is_empty() && opf.title.is_none() {
                            opf.title = Some(t);
                        }
                        cur_tag.clear();
                    }
                    b"creator" if !cur_tag.is_empty() && cur_tag == b"creator" => {
                        let t = text_buf.trim().to_string();
                        if !t.is_empty() && opf.author.is_none() {
                            opf.author = Some(t);
                        }
                        cur_tag.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if !cur_tag.is_empty() {
                    text_buf.push_str(&decode_text(&t));
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    opf
}

/// 从 EPUB3 nav.xhtml 提取 `(title, href, level)`。
fn parse_nav(xml: &str) -> Vec<(String, String, i64)> {
    let mut out = Vec::new();
    let mut r = Reader::from_str(xml);
    let mut ol_depth: i64 = 0;
    let mut in_a = false;
    let mut cur_href = String::new();
    let mut cur_text = String::new();

    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.ln();
                match name.as_slice() {
                    b"ol" => ol_depth += 1,
                    b"a" => {
                        in_a = true;
                        cur_href = attr_val(&e, b"href").unwrap_or_default();
                        cur_text.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = e.ln();
                match name.as_slice() {
                    b"ol" => ol_depth = (ol_depth - 1).max(0),
                    b"a" => {
                        if in_a {
                            let t = cur_text.trim().to_string();
                            if !t.is_empty() && !cur_href.is_empty() {
                                out.push((t, cur_href.clone(), ol_depth.max(1)));
                            }
                            in_a = false;
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if in_a {
                    cur_text.push_str(&decode_text(&t));
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    out
}

/// 从 EPUB2 toc.ncx 提取 `(title, href, level)`。
fn parse_ncx(xml: &str) -> Vec<(String, String, i64)> {
    let mut out = Vec::new();
    let mut r = Reader::from_str(xml);
    let mut navpoint_depth: i64 = 0;
    let mut in_navlabel = false;
    let mut cur_title = String::new();
    let mut cur_src = String::new();
    let mut pending_title = String::new();

    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = e.ln();
                match name.as_slice() {
                    b"navpoint" => {
                        navpoint_depth += 1;
                        cur_title.clear();
                        cur_src.clear();
                    }
                    b"navlabel" => in_navlabel = true,
                    b"text" if in_navlabel => {
                        pending_title.clear();
                    }
                    b"content" => {
                        if let Some(src) = attr_val(&e, b"src") {
                            cur_src = src;
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = e.ln();
                match name.as_slice() {
                    b"navpoint" => {
                        let t = cur_title.trim().to_string();
                        if !t.is_empty() && !cur_src.is_empty() {
                            out.push((t, cur_src.clone(), navpoint_depth.max(1)));
                        }
                        navpoint_depth = (navpoint_depth - 1).max(0);
                    }
                    b"navlabel" => in_navlabel = false,
                    b"text" if in_navlabel => {
                        cur_title = pending_title.clone();
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if in_navlabel {
                    pending_title.push_str(&decode_text(&t));
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    out
}

fn collapse_ws(s: &str) -> String {
    let mut r = String::new();
    let mut prev_space = false;
    for c in s.chars() {
        if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
            if !prev_space {
                r.push(' ');
                prev_space = true;
            }
        } else {
            r.push(c);
            prev_space = false;
        }
    }
    r
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "li"
            | "ul"
            | "ol"
            | "blockquote"
            | "pre"
            | "tr"
            | "td"
            | "table"
            | "figure"
            | "figcaption"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    )
}

#[derive(Debug, Default)]
struct DocExtract {
    text: String,
    runs: Vec<EpubStyleRun>,
    /// 图片 `(src, 正文 UTF-16 偏移)`；偏移处正文里写入一个 `\u{FFFC}` 占位符。
    images: Vec<(String, usize)>,
    /// (local UTF-16 offset, title)
    headings: Vec<(usize, String)>,
}

struct Builder {
    out: String,
    unit_len: usize,
    runs: Vec<EpubStyleRun>,
    images: Vec<(String, usize)>,
    headings: Vec<(usize, String)>,
}

impl Builder {
    fn ensure_newline(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
            self.unit_len += 1;
        }
    }

    /// 写入一个对象替换符 `\u{FFFC}`（插图占位），返回其 UTF-16 偏移。
    fn push_placeholder(&mut self) -> usize {
        // 占位符单独成行，避免嵌入词内影响断行；前后确保换行。
        self.ensure_newline();
        let at = self.unit_len;
        self.out.push('\u{FFFC}');
        self.unit_len += 1;
        self.ensure_newline();
        at
    }

    fn push_text(&mut self, raw: &str, bold: bool, italic: bool, heading: Option<u8>) {
        let cleaned = collapse_ws(raw);
        if cleaned.is_empty() {
            return;
        }
        let mut s = cleaned.as_str();
        if s.starts_with(' ') && (self.out.is_empty() || self.out.ends_with('\n')) {
            s = s.trim_start();
        }
        if s.is_empty() {
            return;
        }
        let start = self.unit_len;
        for c in s.chars() {
            self.out.push(c);
            self.unit_len += c.len_utf16();
        }
        let end = self.unit_len;
        if end > start && (bold || italic || heading.is_some()) {
            if let Some(last) = self.runs.last_mut() {
                if last.end_char_offset == start
                    && last.bold == bold
                    && last.italic == italic
                    && last.heading == heading
                {
                    last.end_char_offset = end;
                    return;
                }
            }
            self.runs.push(EpubStyleRun {
                start_char_offset: start,
                end_char_offset: end,
                bold,
                italic,
                heading,
            });
        }
    }
}

fn get_attr(raw: &str, key: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(pos) = lower[search_from..].find(key) {
        let abs = search_from + pos;
        // 确保是独立属性名（前一个字符为空白）
        let before_ok = abs == 0 || raw.as_bytes()[abs - 1].is_ascii_whitespace();
        let after = raw[abs + key.len()..].trim_start();
        if before_ok {
            if let Some(rest) = after.strip_prefix('=') {
                let rest = rest.trim_start();
                if let Some(q) = rest.chars().next() {
                    if q == '"' || q == '\'' {
                        if let Some(endq) = rest[1..].find(q) {
                            return Some(rest[1..1 + endq].to_string());
                        }
                    } else {
                        let end = rest
                            .find(|c: char| c.is_whitespace() || c == '>')
                            .unwrap_or(rest.len());
                        return Some(rest[..end].to_string());
                    }
                }
            }
        }
        search_from = abs + key.len();
    }
    None
}

/// 手工标签剥离的 HTML→文本提取，同时收集样式区间、标题、图片。
fn extract_html(html: &str) -> DocExtract {
    let cv: Vec<char> = html.chars().collect();
    let mut b = Builder {
        out: String::new(),
        unit_len: 0,
        runs: Vec::new(),
        images: Vec::new(),
        headings: Vec::new(),
    };
    let mut bold: usize = 0;
    let mut italic: usize = 0;
    let mut heading_level: Option<u8> = None;
    let mut heading_buf = String::new();
    let mut heading_start: Option<usize> = None;
    let mut skip: usize = 0;
    // `<head>` contains only metadata (`<title>`, style/link/meta). Feeding its text
    // into the body made every spine document start with a duplicate of its own title
    // (the so-called "two tables of contents" in the reading body). Ignore it entirely.
    let mut in_head = false;

    let mut i = 0usize;
    while i < cv.len() {
        if cv[i] == '<' {
            // 读取一个标签（尊重引号）
            let mut j = i + 1;
            let mut quote: Option<char> = None;
            let mut tag = String::new();
            while j < cv.len() {
                let c = cv[j];
                if let Some(q) = quote {
                    if c == q {
                        quote = None;
                    }
                    tag.push(c);
                } else if c == '"' || c == '\'' {
                    quote = Some(c);
                    tag.push(c);
                } else if c == '>' {
                    break;
                } else {
                    tag.push(c);
                }
                j += 1;
            }
            i = j + 1;

            let t = tag.trim();
            if t.is_empty() || t.starts_with('!') || t.starts_with('?') {
                continue;
            }
            let closing = t.starts_with('/');
            let self_close = t.ends_with('/');
            let body = t.trim_start_matches('/').trim_end_matches('/');
            let name = body
                .split(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();

            match name.as_str() {
                "head" => {
                    if closing {
                        in_head = false;
                    } else if !self_close {
                        in_head = true;
                    }
                }
                "script" | "style" => {
                    if closing {
                        skip = skip.saturating_sub(1);
                    } else if !self_close {
                        skip += 1;
                    }
                }
                "img" => {
                    if !closing {
                        if let Some(src) = get_attr(body, "src") {
                            let at = b.push_placeholder();
                            b.images.push((src, at));
                        }
                    }
                }
                "br" | "hr" => {
                    if !closing {
                        b.ensure_newline();
                    }
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    let lvl = name[1..].parse::<u8>().unwrap_or(1);
                    if closing {
                        b.ensure_newline();
                        if let Some(gs) = heading_start.take() {
                            let title = heading_buf.trim().to_string();
                            if !title.is_empty() {
                                b.headings.push((gs, title));
                            }
                        }
                        heading_buf.clear();
                        heading_level = None;
                        b.ensure_newline();
                    } else if !self_close {
                        b.ensure_newline();
                        heading_start = Some(b.unit_len);
                        heading_buf.clear();
                        heading_level = Some(lvl);
                    }
                }
                "b" | "strong" => {
                    if closing {
                        bold = bold.saturating_sub(1);
                    } else if !self_close {
                        bold += 1;
                    }
                }
                "i" | "em" => {
                    if closing {
                        italic = italic.saturating_sub(1);
                    } else if !self_close {
                        italic += 1;
                    }
                }
                _ => {
                    if is_block(name.as_str()) {
                        b.ensure_newline();
                    }
                }
            }
        } else {
            // 文本直到下一个 '<'
            let mut j = i;
            let mut s = String::new();
            while j < cv.len() && cv[j] != '<' {
                s.push(cv[j]);
                j += 1;
            }
            if skip == 0 && !in_head {
                let hb = heading_level;
                b.push_text(&s, bold > 0, italic > 0, hb);
                if hb.is_some() {
                    // 同步标题缓冲（与 push_text 实际写入的内容保持一致）。
                    let cleaned = collapse_ws(&s);
                    let mut cs = cleaned.as_str();
                    if cs.starts_with(' ')
                        && (heading_buf.is_empty() || heading_buf.ends_with('\n'))
                    {
                        cs = cs.trim_start();
                    }
                    heading_buf.push_str(cs);
                }
            }
            i = j;
        }
    }

    DocExtract {
        text: b.out,
        runs: b.runs,
        images: b.images,
        headings: b.headings,
    }
}

/// 从字节导入 EPUB。
pub fn import_epub_bytes(
    bytes: &[u8],
    original_file_name: &str,
    data_root: &Path,
) -> Result<EpubImport> {
    let content_hash = crate::store::sha256_hex(bytes);

    let mut archive = ZipArchive::new(Cursor::new(bytes.to_vec()))
        .map_err(|e| ImportError::Epub(format!("打开 zip 失败: {e}")))?;

    // 1) container.xml -> rootfile
    let container = read_entry(&mut archive, "META-INF/container.xml")
        .ok_or_else(|| ImportError::Epub("缺少 META-INF/container.xml".into()))?;
    let container = bytes_to_string(&container);
    let opf_path =
        find_rootfile(&container).ok_or_else(|| ImportError::Epub("container 未找到 rootfile".into()))?;

    // 2) OPF
    let opf_bytes = read_entry(&mut archive, &opf_path)
        .ok_or_else(|| ImportError::Epub(format!("缺少 OPF: {opf_path}")))?;
    let opf_xml = bytes_to_string(&opf_bytes);
    let opf = parse_opf(&opf_xml);
    let opf_dir = path_dir(&opf_path);

    let item_by_id = |id: &str| opf.items.iter().find(|it| it.id == id).cloned();

    // 3) 逐 spine 抽取正文
    let mut global = String::new();
    let mut global_units: usize = 0;
    let mut chapters: Vec<EpubChapter> = Vec::new();
    let mut style_runs: Vec<EpubStyleRun> = Vec::new();
    let mut images: Vec<EpubImageRef> = Vec::new();
    // 去重后的图片二进制 `(zip 内路径, 字节)`，待 output_dir 建好后统一落盘。
    let mut image_blobs: Vec<(String, Vec<u8>)> = Vec::new();
    let mut spine_docs: Vec<(String, usize)> = Vec::new(); // (path, doc_start_unit)
    let mut spine_count = 0usize;

    for idref in &opf.spine {
        let Some(item) = item_by_id(idref) else {
            continue;
        };
        if item.media_type.contains("xhtml") || item.media_type.contains("html") || item.href.ends_with(".xhtml") || item.href.ends_with(".html") {
            let path = resolve_path(&opf_dir, &item.href);
            let Some(raw) = read_entry(&mut archive, &path) else {
                continue;
            };
            let doc_xml = bytes_to_string(&raw);
            let ex = extract_html(&doc_xml);
            let doc_start = global_units;
            spine_docs.push((path.clone(), doc_start));
            spine_count += 1;

            // 正文
            global.push_str(&ex.text);
            global_units += ex.text.encode_utf16().count();
            // 文档间用空行分隔
            global.push_str("\n\n");
            global_units += 2;

            // 标题 -> 章节候选
            for (local, title) in &ex.headings {
                chapters.push(EpubChapter {
                    title: title.clone(),
                    start_char_offset: doc_start + local,
                    level: 1,
                });
            }
            // 样式区间偏移平移到全文
            for r in ex.runs {
                style_runs.push(EpubStyleRun {
                    start_char_offset: doc_start + r.start_char_offset,
                    end_char_offset: doc_start + r.end_char_offset,
                    bold: r.bold,
                    italic: r.italic,
                    heading: r.heading,
                });
            }
            // 图片引用（带正文偏移）与图片二进制收集（按 zip 内路径去重）。
            let doc_dir = path_dir(&path);
            for (src, local_off) in ex.images {
                let resolved_path = resolve_path(&doc_dir, &src);
                if !image_blobs.iter().any(|(p, _)| p == &resolved_path) {
                    if let Some(raw) = read_entry(&mut archive, &resolved_path) {
                        if !raw.is_empty() {
                            image_blobs.push((resolved_path.clone(), raw));
                        }
                    }
                }
                images.push(EpubImageRef {
                    chapter_path: path.clone(),
                    src,
                    resolved_path,
                    text_offset: doc_start + local_off,
                    storage_path: None,
                });
            }
        }
    }

    let normalized_text = normalize_newlines(&global);

    // 4) 目录：优先 nav，其次 NCX，最后标题回退
    let spine_index = |path: &str| spine_docs.iter().position(|(p, _)| p == path);
    let mut toc: Vec<EpubChapter> = Vec::new();

    // nav（EPUB3）
    if let Some(nav_item) = opf.items.iter().find(|it| it.properties.split_whitespace().any(|p| p == "nav")) {
        let nav_path = resolve_path(&opf_dir, &nav_item.href);
        if let Some(raw) = read_entry(&mut archive, &nav_path) {
            let nav_xml = bytes_to_string(&raw);
            let nav_dir = path_dir(&nav_path);
            for (title, href, level) in parse_nav(&nav_xml) {
                let target = resolve_path(&nav_dir, &href);
                if let Some(idx) = spine_index(&target) {
                    toc.push(EpubChapter {
                        title,
                        start_char_offset: spine_docs[idx].1,
                        level,
                    });
                }
            }
        }
    }

    // NCX（EPUB2）
    if toc.is_empty() {
        let ncx_item = opf
            .toc_id
            .as_ref()
            .and_then(|id| item_by_id(id))
            .or_else(|| {
                opf.items
                    .iter()
                    .find(|it| it.media_type.contains("dtbncx"))
                    .cloned()
            });
        if let Some(ncx) = ncx_item {
            let ncx_path = resolve_path(&opf_dir, &ncx.href);
            if let Some(raw) = read_entry(&mut archive, &ncx_path) {
                let ncx_xml = bytes_to_string(&raw);
                let ncx_dir = path_dir(&ncx_path);
                for (title, href, level) in parse_ncx(&ncx_xml) {
                    let target = resolve_path(&ncx_dir, &href);
                    if let Some(idx) = spine_index(&target) {
                        toc.push(EpubChapter {
                            title,
                            start_char_offset: spine_docs[idx].1,
                            level,
                        });
                    }
                }
            }
        }
    }

    // 无目次：用文档内标题
    if toc.is_empty() {
        toc = chapters.clone();
    }
    // 去重 & 排序
    toc.sort_by_key(|c| c.start_char_offset);
    toc.dedup_by(|a, b| a.start_char_offset == b.start_char_offset);
    if toc.is_empty() {
        toc.push(EpubChapter {
            title: opf.title.clone().unwrap_or_else(|| "开始".to_string()),
            start_char_offset: 0,
            level: 0,
        });
    }
    // 章节若不以 0 开头，补一个开篇锚点
    if toc.first().map(|c| c.start_char_offset).unwrap_or(0) != 0 {
        toc.insert(
            0,
            EpubChapter {
                title: opf.title.clone().unwrap_or_else(|| "开始".to_string()),
                start_char_offset: 0,
                level: 0,
            },
        );
    }

    // 5) 落盘
    let title = opf.title.clone().unwrap_or_else(|| {
        original_file_name
            .trim_end_matches(".epub")
            .trim_end_matches(".EPUB")
            .to_string()
    });
    let normalized_hash = crate::store::sha256_hex(normalized_text.as_bytes());
    let normalized_character_length = normalized_text.encode_utf16().count();

    let output_dir = data_root.join("books").join("epub").join(&content_hash);
    std::fs::create_dir_all(&output_dir)?;
    std::fs::write(output_dir.join("normalized.txt"), normalized_text.as_bytes())?;

    // 5.1) 插图落盘：images/<N>.<ext>，并把绝对路径回填到对应 EpubImageRef.storage_path。
    let images_dir = output_dir.join("images");
    let mut image_files: Vec<String> = Vec::new();
    if !image_blobs.is_empty() {
        std::fs::create_dir_all(&images_dir)?;
    }
    for (idx, (resolved, raw)) in image_blobs.iter().enumerate() {
        let ext = image_ext(resolved, raw);
        let file_name = format!("{idx}.{ext}");
        let dest = images_dir.join(&file_name);
        std::fs::write(&dest, raw)?;
        image_files.push(format!("images/{file_name}"));
        let dest_str = dest.to_string_lossy().into_owned();
        for img in images.iter_mut() {
            if &img.resolved_path == resolved {
                img.storage_path = Some(dest_str.clone());
            }
        }
    }

    let manifest = EpubManifest {
        content_hash: content_hash.clone(),
        normalized_hash: normalized_hash.clone(),
        normalized_character_length,
        title: title.clone(),
        author: opf.author.clone(),
        spine_count,
        chapter_count: toc.len(),
        image_count: images.len(),
        style_run_count: style_runs.len(),
        image_files,
        created_at_unix: now_unix(),
    };
    std::fs::write(
        output_dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?.as_bytes(),
    )?;

    Ok(EpubImport {
        content_hash,
        normalized_hash,
        normalized_character_length,
        title,
        author: opf.author,
        normalized_text,
        chapters: toc,
        style_runs,
        images,
        output_dir,
        manifest,
    })
}

/// 从磁盘文件导入 EPUB。
pub fn import_epub_file(source: &Path, data_root: &Path) -> Result<EpubImport> {
    let bytes = std::fs::read(source)?;
    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unnamed.epub");
    import_epub_bytes(&bytes, name, data_root)
}

// 便于在未使用 `Write` 时保持导入（zip writer 在测试中使用）。
#[allow(dead_code)]
fn _assert_write() {
    fn _f<T: Write>() {}
}

/// Detect rows accidentally extracted from XHTML `<head><title>` by older versions.
///
/// Legacy `extract_html` did not skip `<head>`, so every spine document began with
/// `<title>…</title>` followed by pretty-print whitespace. The body heading then appeared
/// again right below it (`h1`/`h2`). Candidates are non-empty lines with trailing spaces
/// whose next non-empty line repeats the same title, or (for a cover page) starts with the
/// image placeholder. Returns half-open UTF-16 removal ranges including the line newline.
pub fn legacy_head_title_removals(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    let total_units = text.encode_utf16().count();
    let lines: Vec<&str> = text.split('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        let units = line.encode_utf16().count();
        let line_start = offset;
        offset += units + 1; // include the following '\n' (last line allowance harmless)
        if line.is_empty() || line.trim_end().len() == line.len() {
            continue;
        }
        let title = line.trim();
        if title.is_empty() {
            continue;
        }
        let mut next_idx = i + 1;
        while next_idx < lines.len() && lines[next_idx].trim().is_empty() {
            next_idx += 1;
        }
        let Some(next) = lines.get(next_idx) else {
            continue;
        };
        let next_trim = next.trim();
        let looks_like_head_artifact = next_trim == title
            || next_trim.starts_with('\u{FFFC}')
            || (title == "封面" && next_trim.is_empty());
        if looks_like_head_artifact {
            let end = (line_start + units + 1).min(total_units);
            if end > line_start {
                out.push((line_start, end));
            }
        }
    }
    out
}

/// Remove UTF-16 ranges from `text` (used once to repair legacy imported EPUB rows).
pub fn remove_utf16_ranges(text: &str, ranges: &[(usize, usize)]) -> String {
    if ranges.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut ri = 0usize;
    for ch in text.chars() {
        let w = ch.len_utf16();
        while ri < ranges.len() && cursor >= ranges[ri].1 {
            ri += 1;
        }
        let keep = !(ri < ranges.len() && cursor >= ranges[ri].0 && cursor < ranges[ri].1);
        if keep {
            out.push(ch);
        }
        cursor += w;
    }
    out
}

/// Map an old UTF-16 locator into the repaired text. Locators inside a removed head-title
/// row collapse to the start of the following real heading.
pub fn map_utf16_locator(locator: usize, ranges: &[(usize, usize)]) -> usize {
    let mut removed = 0usize;
    for &(s, e) in ranges {
        if locator >= e {
            removed += e - s;
        } else if locator > s {
            return s.saturating_sub(removed);
        } else {
            break;
        }
    }
    locator.saturating_sub(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn build_sample_epub() -> Vec<u8> {
        let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = SimpleFileOptions::default();
        let mut put = |name: &str, data: &str| {
            zw.start_file(name, opt).unwrap();
            zw.write_all(data.as_bytes()).unwrap();
        };

        put(
            "META-INF/container.xml",
            r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
        );
        put(
            "OEBPS/content.opf",
            r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>测试之书</dc:title>
    <dc:creator>测试作者</dc:creator>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="c1" href="chap1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="chap2.xhtml" media-type="application/xhtml+xml"/>
    <item id="img" href="pic.png" media-type="image/png"/>
  </manifest>
  <spine>
    <itemref idref="c1"/>
    <itemref idref="c2"/>
  </spine>
</package>"#,
        );
        put(
            "OEBPS/nav.xhtml",
            r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<body><nav epub:type="toc"><ol>
  <li><a href="chap1.xhtml">第一章 初见</a></li>
  <li><a href="chap2.xhtml">第二章 再会</a></li>
</ol></nav></body></html>"#,
        );
        put(
            "OEBPS/chap1.xhtml",
            r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>第一章 初见</h1>
<p>夜色像一块温润的墨玉，缓缓铺在城市上空。</p>
<p>这里有 <b>加粗</b> 和 <i>斜体</i> 的句子。</p>
<img src="pic.png" alt="图"/>
</body></html>"#,
        );
        put(
            "OEBPS/chap2.xhtml",
            r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>第二章 再会</h1>
<p>他回头望了一眼故乡，山高水远，江湖路长。</p>
</body></html>"#,
        );
        zw.finish().unwrap().into_inner()
    }

    #[test]
    fn imports_sample_epub() {
        let bytes = build_sample_epub();
        let dir = std::env::temp_dir().join(format!("youmeng_epub_test_{}", now_unix()));
        let _ = std::fs::remove_dir_all(&dir);
        let imp = import_epub_bytes(&bytes, "sample.epub", &dir).unwrap();

        assert_eq!(imp.title, "测试之书");
        assert_eq!(imp.author.as_deref(), Some("测试作者"));
        assert_eq!(imp.manifest.spine_count, 2);
        assert!(imp.normalized_text.contains("夜色像一块温润的墨玉"));
        assert!(imp.normalized_text.contains("山高水远"));
        // 章节目录来自 nav
        let titles: Vec<&str> = imp.chapters.iter().map(|c| c.title.as_str()).collect();
        assert!(titles.contains(&"第一章 初见"), "chapters={titles:?}");
        assert!(titles.contains(&"第二章 再会"));
        // 第一章应从 0 开始
        assert_eq!(imp.chapters[0].start_char_offset, 0);
        // 样式：至少有一个 bold 与一个 italic
        assert!(imp.style_runs.iter().any(|r| r.bold), "应检出加粗");
        assert!(imp.style_runs.iter().any(|r| r.italic), "应检出斜体");
        assert!(imp.style_runs.iter().any(|r| r.heading.is_some()), "应检出标题");
        // 图片引用被解析
        assert!(imp.images.iter().any(|i| i.resolved_path == "OEBPS/pic.png"));

        // 落盘
        let out = dir.join("books/epub").join(&imp.content_hash);
        assert!(out.join("normalized.txt").exists());
        assert!(out.join("manifest.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collapse_ws_and_attrs() {
        assert_eq!(collapse_ws("  a \n\t b  "), " a b ");
        assert_eq!(get_attr("img src=\"a.png\" alt=\"x\"", "src").as_deref(), Some("a.png"));
        assert_eq!(get_attr("a href='b.xhtml'", "href").as_deref(), Some("b.xhtml"));
    }

    #[test]
    fn resolve_paths() {
        assert_eq!(resolve_path("OEBPS", "chap1.xhtml"), "OEBPS/chap1.xhtml");
        assert_eq!(resolve_path("OEBPS/text", "../images/a.png"), "OEBPS/images/a.png");
        assert_eq!(resolve_path("OEBPS", "chap.xhtml#frag"), "OEBPS/chap.xhtml");
    }

    /// 一个 1x1 RGB 红色 PNG（69 字节），用于验证插图落盘。
    const TINY_PNG: [u8; 69] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8,
        2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 184, 163, 161,
        1, 0, 3, 16, 1, 45, 46, 142, 37, 218, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    fn build_epub_with_png() -> Vec<u8> {
        let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = SimpleFileOptions::default();
        let mut put = |name: &str, data: &[u8]| {
            zw.start_file(name, opt).unwrap();
            zw.write_all(data).unwrap();
        };
        put(
            "META-INF/container.xml",
            br#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
        );
        put(
            "OEBPS/content.opf",
            r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>图册</dc:title></metadata>
  <manifest>
    <item id="c1" href="chap1.xhtml" media-type="application/xhtml+xml"/>
    <item id="img" href="images/red.png" media-type="image/png"/>
  </manifest>
  <spine><itemref idref="c1"/></spine>
</package>"#
                .as_bytes(),
        );
        put(
            "OEBPS/chap1.xhtml",
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body>\
             <h1>带图的一章</h1><p>正文前。</p>\
             <img src=\"images/red.png\" alt=\"红点\"/>\
             <p>正文后。</p></body></html>"
                .as_bytes(),
        );
        put("OEBPS/images/red.png", &TINY_PNG);
        zw.finish().unwrap().into_inner()
    }

    #[test]
    fn writes_epub_image_assets_to_disk() {
        let bytes = build_epub_with_png();
        let dir = std::env::temp_dir().join(format!("youmeng_epub_img_{}", now_unix()));
        let _ = std::fs::remove_dir_all(&dir);
        let imp = import_epub_bytes(&bytes, "pic.epub", &dir).unwrap();

        // 至少有 1 条图片引用，且带正文偏移（占位符）。
        assert_eq!(imp.images.len(), 1, "应解析到 1 处图片引用");
        let img = &imp.images[0];
        assert!(imp.normalized_text.contains('\u{FFFC}'), "正文应含图片占位符");
        let storage = img
            .storage_path
            .as_deref()
            .expect("图片应已落盘并记录 storage_path");
        assert!(
            std::path::Path::new(storage).exists(),
            "落盘文件不存在: {storage}"
        );
        let raw = std::fs::read(storage).unwrap();
        assert!(!raw.is_empty(), "落盘图片字节不能为空");
        assert_eq!(&raw[..4], &[0x89, b'P', b'N', b'G'], "应为 PNG");
        // manifest 里记录了 image_files。
        assert_eq!(imp.manifest.image_files.len(), 1);
        assert!(imp.manifest.image_files[0].starts_with("images/"));
        // 图片路径位于 books/epub/<hash>/images/ 下。
        let out = dir.join("books/epub").join(&imp.content_hash);
        assert!(std::path::Path::new(storage).starts_with(&out));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn xhtml_head_titles_never_become_body_text() {
        let html = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head>
  <title>第一卷 第1章 重生</title>
  <style>body { color: red; }</style>
  <meta charset="utf-8"/>
</head><body>
  <h1>第一卷 第1章 重生</h1>
  <p>正文只应出现一次标题。</p>
</body></html>"#;
        let ex = extract_html(html);
        assert_eq!(ex.text.matches("第一卷 第1章 重生").count(), 1, "text={:?}", ex.text);
        assert!(ex.text.starts_with("第一卷 第1章 重生"), "head metadata leaked: {:?}", ex.text);
        assert!(!ex.text.contains("color: red"));
        assert_eq!(ex.headings.len(), 1);
        assert_eq!(ex.headings[0], (0, "第一卷 第1章 重生".to_string()));
        assert!(ex.runs.iter().any(|r| r.heading == Some(1) && r.start_char_offset == 0));
    }

    #[test]
    fn legacy_head_artifact_repair_removes_only_pretty_print_titles() {
        let old = "封面    \n\u{FFFC}\n\n\n重生1958    \n重生1958\n小鱼吃辣椒\n第一卷 第1章 重生    \n第一卷 第1章 重生\n08年的冬天。";
        let ranges = legacy_head_title_removals(old);
        assert_eq!(ranges.len(), 3, "cover + book title + chapter title only");
        let units: Vec<u16> = old.encode_utf16().collect();
        let removed: Vec<String> = ranges
            .iter()
            .map(|&(s, e)| String::from_utf16_lossy(&units[s..e]))
            .collect();
        assert_eq!(removed, vec!["封面    \n", "重生1958    \n", "第一卷 第1章 重生    \n"]);
        let new = remove_utf16_ranges(old, &ranges);
        assert_eq!(new, "\u{FFFC}\n\n\n重生1958\n小鱼吃辣椒\n第一卷 第1章 重生\n08年的冬天。");
        assert_eq!(new.matches("第一卷 第1章 重生").count(), 1);
        // Old locator at the start of a removed head row maps to the following real heading.
        let old_chapter_loc = old.find("第一卷").unwrap();
        let old_chapter_utf16: usize = old[..old_chapter_loc].encode_utf16().count();
        let new_chapter_loc = new.find("第一卷").unwrap();
        let new_chapter_utf16: usize = new[..new_chapter_loc].encode_utf16().count();
        assert_eq!(map_utf16_locator(old_chapter_utf16, &ranges), new_chapter_utf16);
        assert_eq!(remove_utf16_ranges(&new, &legacy_head_title_removals(&new)), new);
    }
}
