//! 书籍 / 书单 / 目录模型（纯数据，可序列化）。

use serde::{Deserialize, Serialize};

/// 书籍格式：分流阅读管线（TXT/EPUB 走文本重排，PDF 走 MuPDF 整页光栅化）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BookFormat {
    /// 纯文本（含编码检测/规范化）。
    #[default]
    Txt,
    /// EPUB 电子书（XHTML 正文 + 图片资产）。
    Epub,
    /// PDF（源文件复制落盘，按页渲染）。
    Pdf,
}

impl BookFormat {
    /// 数据库 `format` 列使用的稳定字符串。
    pub fn as_str(&self) -> &'static str {
        match self {
            BookFormat::Txt => "txt",
            BookFormat::Epub => "epub",
            BookFormat::Pdf => "pdf",
        }
    }

    /// 从数据库字符串宽松解析：未知/空一律回退为 `Txt`（向前兼容旧数据）。
    pub fn parse_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "epub" => BookFormat::Epub,
            "pdf" => BookFormat::Pdf,
            _ => BookFormat::Txt,
        }
    }

    /// 是否需要文本重排（TXT/EPUB），PDF 为 `false`。
    pub fn is_reflowable(&self) -> bool {
        matches!(self, BookFormat::Txt | BookFormat::Epub)
    }

    pub fn is_pdf(&self) -> bool {
        matches!(self, BookFormat::Pdf)
    }
}

/// 一处可显示的 EPUB 插图资产（落盘后记录，供阅读页按页加载）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BookImage {
    /// 该图片在规范化正文中的 UTF-16 码元偏移（`\u{FFFC}` 占位符位置）。
    #[serde(default)]
    pub text_offset: usize,
    /// 落盘文件的绝对路径（`books/epub/<hash>/images/<N>.<ext>`）；解码失败/缺失为 `None`。
    #[serde(default)]
    pub storage_path: Option<String>,
    /// 无图时回退显示的替代文本（通常取 `src` / `alt`）。
    #[serde(default)]
    pub alt: String,
}

/// 书单（Collections）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub sort_order: i64,
}

/// 一本书（对齐 `content_items` + `reading_progress` 的读模型）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub id: i64,
    pub collection_id: Option<i64>,
    pub title: String,
    pub author: Option<String>,
    pub source_path: Option<String>,
    pub format: String,
    /// 全文 UTF-16 码元总数。
    pub total_chars: i64,
    /// 阅读进度百分比 [0, 100]。
    pub progress_percent: f64,
    /// 上次阅读位置（UTF-16 码元偏移）。
    pub last_locator: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Book {
    /// 把 `format` 字符串解析为强类型 [`BookFormat`]，供阅读页分流。
    pub fn format_kind(&self) -> BookFormat {
        BookFormat::parse_lossy(&self.format)
    }
}

/// 目录条目。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TocEntry {
    pub id: i64,
    pub item_id: i64,
    pub title: String,
    pub level: i64,
    pub locator: i64,
}
