//! 书籍 / 书单 / 目录模型（纯数据，可序列化）。

use serde::{Deserialize, Serialize};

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

/// 目录条目。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TocEntry {
    pub id: i64,
    pub item_id: i64,
    pub title: String,
    pub level: i64,
    pub locator: i64,
}
