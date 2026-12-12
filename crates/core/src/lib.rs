//! youmeng-core —— 阅读器纯逻辑层（不依赖 GUI，可单测）。
//!
//! 模块划分：
//! - [`settings`]  阅读偏好 `ReaderPreferences`（字段完整对齐设计稿）
//! - [`palette`]   配色方案 `ReaderPaletteId` 与 6 套预设浅/深色
//! - [`locator`]   UTF-16 码元偏移 `Locator` 与 surrogate pair 修正
//! - [`paginate`]  基于 UTF-16 码元计数的简单分页（无 GUI 后备）
//! - [`book`]      书籍 / 书单 / 目录模型
//! - [`store`]     rusqlite 持久化（13 张表 + 最小 CRUD）
//! - [`import`]    TXT 导入全链路（编码检测/规范化/落盘）、章节扫描、EPUB（尽力）
//! - [`search`]    当前书全文子串搜索

pub mod book;
pub mod import;
pub mod locator;
pub mod paginate;
pub mod palette;
pub mod paths;
pub mod prefs_ext;
pub mod search;
pub mod settings;
pub mod store;

pub use book::{Book, BookFormat, BookImage, Collection, TocEntry};
pub use locator::Locator;
pub use paginate::paginate;
pub use palette::{PaletteColors, ReaderPaletteId};
pub use paths::resolve_data_root;
pub use prefs_ext::{
    kv_view_mode, AppSettings, AutoReadPreferences, InputBindings, ReaderCommand, ReaderViewMode,
    KV_APP_THEME_MODE, KV_AUTO_READ, KV_INPUT_BINDINGS_WINDOWS,
};
pub use search::{search_text, SearchHit};
pub use settings::{
    InfoSlot, ReaderPreferences, ScreenAwakeMode, ScreenOrientation, TextAlignment, ThemeMode,
    TimeDisplayMode,
};
pub use store::{sha256_hex, Store, StoreError};
