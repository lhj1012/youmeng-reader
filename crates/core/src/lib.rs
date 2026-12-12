//! xaocen-core —— 阅读器纯逻辑层（不依赖 GUI，可单测）。
//!
//! 模块划分：
//! - [`settings`]  阅读偏好 `ReaderPreferences`（字段完整对齐设计稿）
//! - [`palette`]   配色方案 `ReaderPaletteId` 与 6 套预设浅/深色
//! - [`locator`]   UTF-16 码元偏移 `Locator` 与 surrogate pair 修正
//! - [`paginate`]  基于 UTF-16 码元计数的简单分页
//! - [`book`]      书籍 / 书单 / 目录模型
//! - [`store`]     rusqlite 持久化（13 张表 + 最小 CRUD）

pub mod book;
pub mod locator;
pub mod paginate;
pub mod palette;
pub mod settings;
pub mod store;

pub use book::{Book, Collection, TocEntry};
pub use locator::Locator;
pub use paginate::paginate;
pub use palette::{PaletteColors, ReaderPaletteId};
pub use settings::{
    InfoSlot, ReaderPreferences, ScreenAwakeMode, ScreenOrientation, TextAlignment, ThemeMode,
    TimeDisplayMode,
};
pub use store::{sha256_hex, Store, StoreError};
