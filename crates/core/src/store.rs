//! rusqlite 持久化层：建 13 张表 + 最小 CRUD。
//!
//! 表清单（与设计稿对齐）：
//! `content_sources`, `content_collections`, `content_items`, `content_documents`,
//! `toc_entries`, `import_records`, `reading_progress`, `app_settings`,
//! `reader_preferences`, `reader_font_assets`, `reader_bookmarks`,
//! `reading_history`, `reading_sessions`。

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::book::{Book, Collection};
use crate::prefs_ext::{
    kv_view_mode, AutoReadPreferences, InputBindings, ReaderViewMode, KV_APP_THEME_MODE,
    KV_AUTO_READ, KV_INPUT_BINDINGS_WINDOWS,
};
use crate::settings::{ReaderPreferences, ThemeMode};

/// store 层错误。
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, StoreError>;

const SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS content_sources (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'local',
    path TEXT,
    created_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS content_collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS content_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    collection_id INTEGER REFERENCES content_collections(id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    author TEXT,
    format TEXT NOT NULL DEFAULT 'txt',
    source_path TEXT,
    total_chars INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS content_documents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL REFERENCES content_items(id) ON DELETE CASCADE,
    content TEXT NOT NULL,
    sha256 TEXT,
    created_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS toc_entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL REFERENCES content_items(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    level INTEGER NOT NULL DEFAULT 0,
    locator INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS import_records (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_path TEXT NOT NULL,
    item_id INTEGER REFERENCES content_items(id) ON DELETE SET NULL,
    imported_at INTEGER NOT NULL DEFAULT 0,
    note TEXT
);

CREATE TABLE IF NOT EXISTS reading_progress (
    item_id INTEGER PRIMARY KEY REFERENCES content_items(id) ON DELETE CASCADE,
    locator INTEGER NOT NULL DEFAULT 0,
    percent REAL NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS reader_preferences (
    item_id INTEGER PRIMARY KEY,
    json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS reader_font_assets (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    family TEXT NOT NULL,
    style TEXT NOT NULL DEFAULT 'regular',
    path TEXT NOT NULL,
    sha256 TEXT
);

CREATE TABLE IF NOT EXISTS reader_bookmarks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL REFERENCES content_items(id) ON DELETE CASCADE,
    locator INTEGER NOT NULL DEFAULT 0,
    note TEXT,
    created_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS reading_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL REFERENCES content_items(id) ON DELETE CASCADE,
    locator INTEGER NOT NULL DEFAULT 0,
    read_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS reading_sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id INTEGER NOT NULL REFERENCES content_items(id) ON DELETE CASCADE,
    started_at INTEGER NOT NULL DEFAULT 0,
    ended_at INTEGER,
    chars_read INTEGER NOT NULL DEFAULT 0
);
"#;

/// 13 张表的表名（用于自检 / 文档）。
pub const TABLE_NAMES: [&str; 13] = [
    "content_sources",
    "content_collections",
    "content_items",
    "content_documents",
    "toc_entries",
    "import_records",
    "reading_progress",
    "app_settings",
    "reader_preferences",
    "reader_font_assets",
    "reader_bookmarks",
    "reading_history",
    "reading_sessions",
];

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 计算一段字节的 SHA-256 十六进制摘要。
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 简易持久化封装。
pub struct Store {
    conn: Connection,
}

impl Store {
    /// 内存库（测试 / 无盘场景）。
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Store { conn };
        store.init_schema()?;
        Ok(store)
    }

    /// 打开磁盘库并初始化 schema。
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        let store = Store { conn };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(SCHEMA)?;
        self.migrate_preferences_table()?;
        Ok(())
    }

    /// 把阶段 1 的单行 `reader_preferences(id=1, json)` 平滑迁移到阶段 2 的
    /// 逐本 `reader_preferences(item_id, json)`；旧全局行迁移为 `item_id=0`。
    fn migrate_preferences_table(&self) -> Result<()> {
        let mut has_item_id = false;
        let mut has_id = false;
        {
            let mut stmt = self.conn.prepare("PRAGMA table_info(reader_preferences)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            for name in rows {
                let name = name?;
                if name == "item_id" {
                    has_item_id = true;
                } else if name == "id" {
                    has_id = true;
                }
            }
        }
        if has_id && !has_item_id {
            let legacy: Option<String> = self
                .conn
                .query_row("SELECT json FROM reader_preferences WHERE id = 1", [], |r| {
                    r.get(0)
                })
                .optional()?;
            self.conn.execute_batch(
                "ALTER TABLE reader_preferences RENAME TO reader_preferences_legacy;
                 CREATE TABLE reader_preferences (item_id INTEGER PRIMARY KEY, json TEXT NOT NULL);",
            )?;
            if let Some(j) = legacy {
                self.conn.execute(
                    "INSERT INTO reader_preferences (item_id, json) VALUES (0, ?1)",
                    params![j],
                )?;
            }
            self.conn
                .execute_batch("DROP TABLE reader_preferences_legacy;")?;
        }
        Ok(())
    }

    /// 返回实际存在的表名，按 sqlite_master 顺序。
    pub fn table_names(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ---------- collections ----------

    pub fn insert_collection(&self, name: &str, sort_order: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO content_collections (name, sort_order, created_at) VALUES (?1, ?2, ?3)",
            params![name, sort_order, now()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_collections(&self) -> Result<Vec<Collection>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, sort_order FROM content_collections ORDER BY sort_order, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Collection {
                id: r.get(0)?,
                name: r.get(1)?,
                sort_order: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ---------- books / documents ----------

    /// 插入一本书：写 `content_items` + `content_documents`，并初始化进度行。
    pub fn insert_book(
        &self,
        collection_id: Option<i64>,
        title: &str,
        author: Option<&str>,
        source_path: Option<&str>,
        content: &str,
    ) -> Result<i64> {
        self.insert_book_with_format(
            collection_id,
            title,
            author,
            source_path,
            content,
            crate::book::BookFormat::Txt,
        )
    }

    /// 插入一本带明确格式的书（TXT / EPUB 等需要全文本的格式），并初始化进度行。
    pub fn insert_book_with_format(
        &self,
        collection_id: Option<i64>,
        title: &str,
        author: Option<&str>,
        source_path: Option<&str>,
        content: &str,
        format: crate::book::BookFormat,
    ) -> Result<i64> {
        let total_chars = content.encode_utf16().count() as i64;
        let ts = now();
        // 一次事务写完 items + documents + progress：三句只落一次盘（原子）。
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO content_items (collection_id, title, author, format, source_path, total_chars, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![collection_id, title, author, format.as_str(), source_path, total_chars, ts],
        )?;
        let item_id = self.conn.last_insert_rowid();
        let sha = sha256_hex(content.as_bytes());
        tx.execute(
            "INSERT INTO content_documents (item_id, content, sha256, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![item_id, content, sha, ts],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO reading_progress (item_id, locator, percent, updated_at) VALUES (?1, 0, 0, ?2)",
            params![item_id, ts],
        )?;
        tx.commit()?;
        Ok(item_id)
    }

    /// 插入一本 PDF 书：**不写入 normalized 文本**，只记录格式与落盘后的源文件路径。
    ///
    /// 页数留作惰性（打开时由 MuPDF 读取），`total_chars` 置 0；阅读进度以页索引表示。
    pub fn insert_pdf_book(
        &self,
        collection_id: Option<i64>,
        title: &str,
        author: Option<&str>,
        source_path: Option<&str>,
    ) -> Result<i64> {
        let ts = now();
        self.conn.execute(
            "INSERT INTO content_items (collection_id, title, author, format, source_path, total_chars, created_at, updated_at)
             VALUES (?1, ?2, ?3, 'pdf', ?4, 0, ?5, ?5)",
            params![collection_id, title, author, source_path, ts],
        )?;
        let item_id = self.conn.last_insert_rowid();
        self.conn.execute(
            "INSERT OR IGNORE INTO reading_progress (item_id, locator, percent, updated_at) VALUES (?1, 0, 0, ?2)",
            params![item_id, ts],
        )?;
        Ok(item_id)
    }

    pub fn list_books(&self) -> Result<Vec<Book>> {
        let mut stmt = self.conn.prepare(
            "SELECT i.id, i.collection_id, i.title, i.author, i.source_path, i.format,
                    i.total_chars, COALESCE(p.percent, 0.0), COALESCE(p.locator, 0),
                    i.created_at, i.updated_at
             FROM content_items i
             LEFT JOIN reading_progress p ON p.item_id = i.id
             ORDER BY i.updated_at DESC, i.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Book {
                id: r.get(0)?,
                collection_id: r.get(1)?,
                title: r.get(2)?,
                author: r.get(3)?,
                source_path: r.get(4)?,
                format: r.get(5)?,
                total_chars: r.get(6)?,
                progress_percent: r.get(7)?,
                last_locator: r.get(8)?,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 读取全文。
    pub fn get_book_text(&self, item_id: i64) -> Result<Option<String>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT content FROM content_documents WHERE item_id = ?1 ORDER BY id LIMIT 1",
                params![item_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(text)
    }

    /// 写回阅读进度。
    pub fn update_progress(&self, item_id: i64, locator: usize, percent: f64) -> Result<()> {
        let ts = now();
        self.conn.execute(
            "INSERT INTO reading_progress (item_id, locator, percent, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(item_id) DO UPDATE SET locator = excluded.locator, percent = excluded.percent, updated_at = excluded.updated_at",
            params![item_id, locator as i64, percent, ts],
        )?;
        self.conn.execute(
            "UPDATE content_items SET updated_at = ?2 WHERE id = ?1",
            params![item_id, ts],
        )?;
        Ok(())
    }

    // ---------- preferences（逐本，每本一行 JSON） ----------

    /// 逐本保存阅读偏好（阶段 2 主路径）。
    pub fn save_book_preferences(&self, item_id: i64, prefs: &ReaderPreferences) -> Result<()> {
        let json = serde_json::to_string(prefs)?;
        self.conn.execute(
            "INSERT INTO reader_preferences (item_id, json) VALUES (?1, ?2)
             ON CONFLICT(item_id) DO UPDATE SET json = excluded.json",
            params![item_id, json],
        )?;
        Ok(())
    }

    /// 逐本读回阅读偏好；无记录返回 `None`（调用方回退默认）。
    pub fn load_book_preferences(&self, item_id: i64) -> Result<Option<ReaderPreferences>> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM reader_preferences WHERE item_id = ?1",
                params![item_id],
                |r| r.get(0),
            )
            .optional()?;
        match json {
            Some(j) => Ok(Some(serde_json::from_str(&j)?)),
            None => Ok(None),
        }
    }

    /// 全局（非逐本）偏好：写入 `item_id=0` 的兼容行。保留阶段 1 API。
    pub fn save_preferences(&self, prefs: &ReaderPreferences) -> Result<()> {
        self.save_book_preferences(0, prefs)
    }

    /// 全局偏好读取；无记录返回默认。
    pub fn load_preferences(&self) -> Result<ReaderPreferences> {
        Ok(self
            .load_book_preferences(0)?
            .unwrap_or_default())
    }

    // ---------- app_settings（KV + 类型化 JSON） ----------

    pub fn set_app_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_app_setting(&self, key: &str) -> Result<Option<String>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM app_settings WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(v)
    }

    /// 以 JSON 写一个 KV。`serde_json` 的序列化错误归入 `StoreError::Json`。
    pub fn set_app_json<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let json = serde_json::to_string(value)?;
        self.set_app_setting(key, &json)
    }

    /// 以 JSON 读一个 KV；缺失返回 `None`。
    pub fn get_app_json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        match self.get_app_setting(key)? {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    /// 应用主题（`app.themeMode` 存 "system"/"light"/"dark" 字符串）。
    pub fn load_app_theme(&self) -> Result<ThemeMode> {
        Ok(match self.get_app_setting(KV_APP_THEME_MODE)?.as_deref() {
            Some("light") => ThemeMode::Light,
            Some("dark") => ThemeMode::Dark,
            Some("system") => ThemeMode::System,
            _ => ThemeMode::System,
        })
    }

    pub fn save_app_theme(&self, mode: ThemeMode) -> Result<()> {
        let s = match mode {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        self.set_app_setting(KV_APP_THEME_MODE, s)
    }

    /// Windows 按键绑定（JSON）。
    pub fn load_input_bindings(&self) -> Result<InputBindings> {
        Ok(self
            .get_app_json::<InputBindings>(KV_INPUT_BINDINGS_WINDOWS)?
            .unwrap_or_default())
    }

    pub fn save_input_bindings(&self, bindings: &InputBindings) -> Result<()> {
        self.set_app_json(KV_INPUT_BINDINGS_WINDOWS, bindings)
    }

    /// AutoRead 偏好（JSON）。
    pub fn load_auto_read(&self) -> Result<AutoReadPreferences> {
        Ok(self
            .get_app_json::<AutoReadPreferences>(KV_AUTO_READ)?
            .unwrap_or_default()
            .clamped())
    }

    pub fn save_auto_read(&self, prefs: &AutoReadPreferences) -> Result<()> {
        self.set_app_json(KV_AUTO_READ, &prefs.clamped())
    }

    /// 本书阅读模式（逐本 KV）。
    pub fn load_view_mode(&self, item_id: i64) -> Result<ReaderViewMode> {
        Ok(match self.get_app_setting(&kv_view_mode(item_id))?.as_deref() {
            Some("scroll") => ReaderViewMode::Scroll,
            Some("paged") => ReaderViewMode::Paged,
            _ => ReaderViewMode::default(),
        })
    }

    pub fn save_view_mode(&self, item_id: i64, mode: ReaderViewMode) -> Result<()> {
        let s = match mode {
            ReaderViewMode::Paged => "paged",
            ReaderViewMode::Scroll => "scroll",
        };
        self.set_app_setting(&kv_view_mode(item_id), s)
    }

    // ---------- progress（读） ----------

    /// 读取某本书的进度 `(locator, percent)`；无记录返回 `None`。
    pub fn get_progress(&self, item_id: i64) -> Result<Option<(usize, f64)>> {
        let row = self
            .conn
            .query_row(
                "SELECT locator, percent FROM reading_progress WHERE item_id = ?1",
                params![item_id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)),
            )
            .optional()?;
        Ok(row.map(|(l, p)| (l.max(0) as usize, p)))
    }

    // ---------- toc_entries ----------

    /// 覆盖写入一本书的目录：`(title, level, locator)` 列表。
    pub fn insert_toc_entries(&self, item_id: i64, entries: &[(String, i64, i64)]) -> Result<()> {
        // 旧实现逐条 execute：每条都是一次自动提交 + fsync。实测 1654 章的书在
        // 本机要 4.2 秒，全部卡在 UI 线程（导入"卡住"的真凶之一）。包进一个事务。
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM toc_entries WHERE item_id = ?1",
            params![item_id],
        )?;
        let mut stmt = tx.prepare(
            "INSERT INTO toc_entries (item_id, title, level, locator) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (title, level, locator) in entries {
            stmt.execute(params![item_id, title, level, locator])?;
        }
        drop(stmt);
        tx.commit()?;
        Ok(())
    }

    /// 读取一本书的目录 `(title, level, locator)`。
    pub fn list_toc_entries(&self, item_id: i64) -> Result<Vec<(String, i64, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT title, level, locator FROM toc_entries WHERE item_id = ?1 ORDER BY locator, id",
        )?;
        let rows = stmt.query_map(params![item_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ---------- reader_bookmarks ----------

    pub fn insert_bookmark(
        &self,
        item_id: i64,
        locator: usize,
        note: Option<&str>,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO reader_bookmarks (item_id, locator, note, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![item_id, locator as i64, note, now()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// 返回 `(id, locator, note)`，按位置排序。
    pub fn list_bookmarks(&self, item_id: i64) -> Result<Vec<(i64, usize, Option<String>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, locator, note FROM reader_bookmarks WHERE item_id = ?1 ORDER BY locator, id",
        )?;
        let rows = stmt.query_map(params![item_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?.max(0) as usize,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn delete_bookmark(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM reader_bookmarks WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// 从书架删除一本书及其阅读数据。书籍文件本身保留在磁盘上，不做外部删除。
    pub fn delete_book(&self, item_id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM reader_preferences WHERE item_id = ?1", params![item_id])?;
        tx.execute(
            "DELETE FROM app_settings WHERE key IN (?1, ?2)",
            params![
                crate::prefs_ext::kv_view_mode(item_id),
                format!("book.images.{item_id}")
            ],
        )?;
        // content_documents / toc_entries / reading_progress / reader_bookmarks /
        // reading_history / reading_sessions 由外键 ON DELETE CASCADE 清理。
        tx.execute("DELETE FROM content_items WHERE id = ?1", params![item_id])?;
        tx.commit()?;
        Ok(())
    }

    // ---------- book images（EPUB 插图资产，按 item 存一条 JSON） ----------

    /// 覆盖保存一本书的插图清单（落盘路径 + 正文偏移 + alt）。
    pub fn save_book_images(&self, item_id: i64, images: &[crate::book::BookImage]) -> Result<()> {
        let key = format!("book.images.{item_id}");
        self.set_app_json(&key, &images)
    }

    /// 读取一本书的插图清单；无记录返回空向量。
    pub fn load_book_images(&self, item_id: i64) -> Result<Vec<crate::book::BookImage>> {
        let key = format!("book.images.{item_id}");
        Ok(self
            .get_app_json::<Vec<crate::book::BookImage>>(&key)?
            .unwrap_or_default())
    }

    /// One-time repair for EPUB books imported by older builds whose XHTML extractor also
    /// read `<head><title>` as body text. Removes those duplicate title rows and rebases
    /// TOC / progress / bookmark / history locators and stored inline-image offsets.
    pub fn migrate_legacy_epub_head_titles(&self) -> Result<usize> {
        const KEY: &str = "migration.epub_head_title_v1";
        if self.get_app_setting(KEY)?.as_deref() == Some("1") {
            return Ok(0);
        }
        let mut docs: Vec<(i64, String)> = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT i.id, d.content FROM content_items i JOIN content_documents d ON d.item_id = i.id
                 WHERE i.format = 'epub' ORDER BY i.id",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            for r in rows {
                docs.push(r?);
            }
        }
        let mut fixed = 0usize;
        for (item_id, old_text) in docs {
            let ranges = crate::import::epub::legacy_head_title_removals(&old_text);
            if ranges.is_empty() {
                continue;
            }
            let new_text = crate::import::epub::remove_utf16_ranges(&old_text, &ranges);
            let new_units = new_text.encode_utf16().count().max(1);
            let toc = self.list_toc_entries(item_id).unwrap_or_default();
            let marks = self.list_bookmarks(item_id).unwrap_or_default();
            let progress = self.get_progress(item_id).ok().flatten();
            let mut history: Vec<(i64, usize)> = Vec::new();
            if let Ok(mut stmt) = self
                .conn
                .prepare("SELECT id, locator FROM reading_history WHERE item_id = ?1")
            {
                if let Ok(rows) = stmt.query_map(params![item_id], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?.max(0) as usize))
                }) {
                    for row in rows.flatten() {
                        history.push(row);
                    }
                }
            }
            let mut images = self.load_book_images(item_id).unwrap_or_default();
            for img in &mut images {
                img.text_offset = crate::import::epub::map_utf16_locator(img.text_offset, &ranges);
            }
            let ts = now();
            let sha = sha256_hex(new_text.as_bytes());
            let tx = self.conn.unchecked_transaction()?;
            tx.execute(
                "UPDATE content_documents SET content = ?1, sha256 = ?2 WHERE item_id = ?3",
                params![new_text, sha, item_id],
            )?;
            tx.execute(
                "UPDATE content_items SET total_chars = ?1, updated_at = ?2 WHERE id = ?3",
                params![new_units as i64, ts, item_id],
            )?;
            {
                let mut stmt = tx.prepare(
                    "UPDATE toc_entries SET locator = ?1 WHERE item_id = ?2 AND locator = ?3",
                )?;
                for (_, _, locator) in &toc {
                    let new_loc =
                        crate::import::epub::map_utf16_locator((*locator).max(0) as usize, &ranges);
                    stmt.execute(params![new_loc as i64, item_id, locator])?;
                }
            }
            for (id, locator, _) in &marks {
                let new_loc = crate::import::epub::map_utf16_locator(*locator, &ranges);
                tx.execute(
                    "UPDATE reader_bookmarks SET locator = ?1 WHERE id = ?2",
                    params![new_loc as i64, id],
                )?;
            }
            for (id, locator) in history {
                let new_loc = crate::import::epub::map_utf16_locator(locator, &ranges);
                tx.execute(
                    "UPDATE reading_history SET locator = ?1 WHERE id = ?2",
                    params![new_loc as i64, id],
                )?;
            }
            if let Some((old_loc, _)) = progress {
                let new_loc = crate::import::epub::map_utf16_locator(old_loc, &ranges);
                let pct = (new_loc as f64 / new_units as f64 * 100.0).clamp(0.0, 100.0);
                tx.execute(
                    "UPDATE reading_progress SET locator = ?1, percent = ?2, updated_at = ?3 WHERE item_id = ?4",
                    params![new_loc as i64, pct, ts, item_id],
                )?;
            }
            tx.commit()?;
            if !images.is_empty() {
                let _ = self.save_book_images(item_id, &images);
            }
            fixed += 1;
        }
        self.set_app_setting(KEY, "1")?;
        Ok(fixed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ReaderPaletteId;
    use crate::settings::{InfoSlot, TextAlignment, ThemeMode};

    #[test]
    fn creates_all_13_tables() {
        let store = Store::open_in_memory().unwrap();
        let names = store.table_names().unwrap();
        for t in TABLE_NAMES {
            assert!(names.iter().any(|n| n == t), "缺少表 {t}");
        }
        assert_eq!(names.len(), 13);
    }

    #[test]
    fn preferences_roundtrip_equal() {
        let store = Store::open_in_memory().unwrap();

        // 空库读回默认值。
        let got = store.load_preferences().unwrap();
        assert_eq!(got, ReaderPreferences::default());

        // 写入一个非默认偏好再读回，必须完全相等。
        let mut p = ReaderPreferences::default();
        p.font_size = 23.0;
        p.line_height = 1.5;
        p.paragraph_spacing = 8.0;
        p.first_line_indent = 2.0;
        p.padding_left = 32.0;
        p.padding_right = 40.0;
        p.text_alignment = TextAlignment::Justify;
        p.theme_mode = ThemeMode::Dark;
        p.palette_id = ReaderPaletteId::InkBlack;
        p.light_text_color = Some(0xff112233);
        p.dark_bg_color = Some(0xff000000);
        p.chapter_info_slot = InfoSlot::BottomCenter;
        p.screen_awake_inactivity_minutes = 60;

        store.save_preferences(&p).unwrap();
        let back = store.load_preferences().unwrap();
        assert_eq!(p, back);

        // 覆盖写也要生效。
        let mut p2 = p.clone();
        p2.font_size = 14.0;
        store.save_preferences(&p2).unwrap();
        assert_eq!(store.load_preferences().unwrap(), p2);
    }

    #[test]
    fn book_and_progress_crud() {
        let store = Store::open_in_memory().unwrap();
        let cid = store.insert_collection("我的书架", 0).unwrap();
        let cols = store.list_collections().unwrap();
        assert_eq!(cols.len(), 1);
        assert_eq!(cols[0].name, "我的书架");

        let id = store
            .insert_book(Some(cid), "测试书", Some("作者"), Some("/tmp/a.txt"), "你好世界")
            .unwrap();
        let books = store.list_books().unwrap();
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].title, "测试书");
        assert_eq!(books[0].total_chars, 4);
        assert_eq!(books[0].progress_percent, 0.0);

        assert_eq!(store.get_book_text(id).unwrap().as_deref(), Some("你好世界"));

        store.update_progress(id, 2, 50.0).unwrap();
        let books = store.list_books().unwrap();
        assert_eq!(books[0].progress_percent, 50.0);
        assert_eq!(books[0].last_locator, 2);
    }

    #[test]
    fn app_settings_crud() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.get_app_setting("theme").unwrap(), None);
        store.set_app_setting("theme", "dark").unwrap();
        assert_eq!(store.get_app_setting("theme").unwrap().as_deref(), Some("dark"));
        store.set_app_setting("theme", "light").unwrap();
        assert_eq!(store.get_app_setting("theme").unwrap().as_deref(), Some("light"));
    }

    #[test]
    fn sha256_known_vector() {
        // "abc" 的 SHA-256 已知值。
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn toc_progress_and_bookmarks_crud() {
        let store = Store::open_in_memory().unwrap();
        let id = store
            .insert_book(None, "书", None, None, "第一章\n正文\n第二章\n正文")
            .unwrap();

        // 进度读回
        assert_eq!(store.get_progress(id).unwrap(), Some((0, 0.0)));
        store.update_progress(id, 5, 33.0).unwrap();
        assert_eq!(store.get_progress(id).unwrap(), Some((5, 33.0)));

        // 目录覆盖写入 + 读取
        let toc = vec![
            ("第一章".to_string(), 1i64, 0i64),
            ("第二章".to_string(), 1i64, 4i64),
        ];
        store.insert_toc_entries(id, &toc).unwrap();
        let got = store.list_toc_entries(id).unwrap();
        assert_eq!(got, toc);
        // 再次写入应覆盖而非累加
        store
            .insert_toc_entries(id, &[("新章".to_string(), 0i64, 0i64)])
            .unwrap();
        assert_eq!(store.list_toc_entries(id).unwrap().len(), 1);

        // 书签增删
        let b1 = store.insert_bookmark(id, 4, Some("记号")).unwrap();
        let b2 = store.insert_bookmark(id, 8, None).unwrap();
        let marks = store.list_bookmarks(id).unwrap();
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].1, 4);
        assert_eq!(marks[0].2.as_deref(), Some("记号"));
        store.delete_bookmark(b1).unwrap();
        let marks = store.list_bookmarks(id).unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].0, b2);
    }

    #[test]
    fn per_book_preferences_are_isolated() {
        let store = Store::open_in_memory().unwrap();
        let a = store.insert_book(None, "A", None, None, "aaa").unwrap();
        let b = store.insert_book(None, "B", None, None, "bbb").unwrap();

        // 无记录时返回 None。
        assert_eq!(store.load_book_preferences(a).unwrap(), None);

        let mut pa = ReaderPreferences::default();
        pa.font_size = 30.0;
        let mut pb = ReaderPreferences::default();
        pb.font_size = 13.0;
        store.save_book_preferences(a, &pa).unwrap();
        store.save_book_preferences(b, &pb).unwrap();

        assert_eq!(store.load_book_preferences(a).unwrap().unwrap(), pa);
        assert_eq!(store.load_book_preferences(b).unwrap().unwrap(), pb);
        // 覆盖写。
        pa.font_size = 15.0;
        store.save_book_preferences(a, &pa).unwrap();
        assert_eq!(store.load_book_preferences(a).unwrap().unwrap().font_size, 15.0);
    }

    #[test]
    fn kv_app_theme_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        // 默认跟随系统。
        assert_eq!(store.load_app_theme().unwrap(), ThemeMode::System);
        store.save_app_theme(ThemeMode::Dark).unwrap();
        assert_eq!(store.load_app_theme().unwrap(), ThemeMode::Dark);
        store.save_app_theme(ThemeMode::Light).unwrap();
        assert_eq!(store.load_app_theme().unwrap(), ThemeMode::Light);
        // 直接核对底层 KV 值。
        assert_eq!(
            store.get_app_setting("app.themeMode").unwrap().as_deref(),
            Some("light")
        );
    }

    #[test]
    fn kv_input_bindings_roundtrip() {
        use crate::prefs_ext::ReaderCommand;
        let store = Store::open_in_memory().unwrap();
        let mut b = store.load_input_bindings().unwrap();
        assert_eq!(b.binding(ReaderCommand::NextPage), "ArrowRight");
        b.set(ReaderCommand::NextPage, "Space");
        b.set(ReaderCommand::OpenToc, "O");
        store.save_input_bindings(&b).unwrap();
        let back = store.load_input_bindings().unwrap();
        assert_eq!(back.binding(ReaderCommand::NextPage), "Space");
        assert_eq!(back.binding(ReaderCommand::OpenToc), "O");
        // 底层是 JSON。
        let raw = store
            .get_app_setting("reader.inputBindings.windows.v1")
            .unwrap()
            .unwrap();
        assert!(raw.contains("next_page"));
    }

    #[test]
    fn kv_auto_read_roundtrip_and_clamp() {
        use crate::prefs_ext::AutoReadPreferences;
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.load_auto_read().unwrap(), AutoReadPreferences::default());
        let p = AutoReadPreferences {
            vertical_speed: 88,
            page_interval_seconds: 12,
        };
        store.save_auto_read(&p).unwrap();
        assert_eq!(store.load_auto_read().unwrap(), p);
        // 越界值落库前被 clamp。
        let bad = AutoReadPreferences {
            vertical_speed: 0,
            page_interval_seconds: 0,
        };
        store.save_auto_read(&bad).unwrap();
        let got = store.load_auto_read().unwrap();
        assert_eq!(got.vertical_speed, AutoReadPreferences::SPEED_MIN);
        assert_eq!(got.page_interval_seconds, AutoReadPreferences::INTERVAL_MIN);
    }

    #[test]
    fn kv_view_mode_per_book() {
        let store = Store::open_in_memory().unwrap();
        let a = store.insert_book(None, "A", None, None, "aaa").unwrap();
        let b = store.insert_book(None, "B", None, None, "bbb").unwrap();
        assert_eq!(store.load_view_mode(a).unwrap(), ReaderViewMode::Paged);
        store.save_view_mode(a, ReaderViewMode::Scroll).unwrap();
        assert_eq!(store.load_view_mode(a).unwrap(), ReaderViewMode::Scroll);
        // 另一本不受影响。
        assert_eq!(store.load_view_mode(b).unwrap(), ReaderViewMode::Paged);
    }

    #[test]
    fn migrates_legacy_single_row_preferences_table() {
        use rusqlite::Connection;
        // 用一个临时文件库，先建阶段 1 的旧 schema（reader_preferences id=1 单行）。
        let path = std::env::temp_dir().join(format!(
            "youmeng_mig_test_{}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE reader_preferences (id INTEGER PRIMARY KEY CHECK (id = 1), json TEXT NOT NULL);",
            )
            .unwrap();
            let mut p = ReaderPreferences::default();
            p.font_size = 27.0;
            let json = serde_json::to_string(&p).unwrap();
            conn.execute(
                "INSERT INTO reader_preferences (id, json) VALUES (1, ?1)",
                rusqlite::params![json],
            )
            .unwrap();
        }
        // Store::open 应自动迁移为 item_id 表，并把旧全局行迁移为 item_id=0。
        let store = Store::open(&path).unwrap();
        let got = store.load_preferences().unwrap();
        assert_eq!(got.font_size, 27.0, "旧全局偏好应迁移到 item_id=0");
        // 新表支持逐本。
        let id = store.insert_book(None, "X", None, None, "x").unwrap();
        let mut p2 = ReaderPreferences::default();
        p2.font_size = 12.0;
        store.save_book_preferences(id, &p2).unwrap();
        assert_eq!(store.load_book_preferences(id).unwrap().unwrap().font_size, 12.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn inserts_books_with_explicit_format() {
        use crate::book::BookFormat;
        let store = Store::open_in_memory().unwrap();
        let txt = store
            .insert_book_with_format(None, "T", None, None, "正文", BookFormat::Txt)
            .unwrap();
        let epub = store
            .insert_book_with_format(None, "E", None, Some("/x.epub"), "正文", BookFormat::Epub)
            .unwrap();
        let pdf = store
            .insert_pdf_book(None, "P", Some("作者"), Some("/tmp/books/pdf/h/source.pdf"))
            .unwrap();

        let books = store.list_books().unwrap();
        let find = |id: i64| books.iter().find(|b| b.id == id).unwrap().clone();
        assert_eq!(find(txt).format_kind(), BookFormat::Txt);
        assert_eq!(find(epub).format_kind(), BookFormat::Epub);
        let pb = find(pdf);
        assert_eq!(pb.format_kind(), BookFormat::Pdf);
        assert_eq!(pb.total_chars, 0, "PDF 不应写入全文本");
        assert_eq!(pb.author.as_deref(), Some("作者"));
        // PDF 没有 content_documents，正文读取应为 None（走 PDF 分支，而非文本分支）。
        assert_eq!(store.get_book_text(pdf).unwrap(), None);
        // PDF 进度以页索引写入 locator。
        store.update_progress(pdf, 7, 25.0).unwrap();
        let books = store.list_books().unwrap();
        let pb = books.iter().find(|b| b.id == pdf).unwrap();
        assert_eq!(pb.last_locator, 7);
        assert_eq!(pb.progress_percent, 25.0);
    }

    #[test]
    fn book_images_roundtrip() {
        use crate::book::BookImage;
        let store = Store::open_in_memory().unwrap();
        let id = store.insert_book(None, "配图书", None, None, "abc").unwrap();
        assert!(store.load_book_images(id).unwrap().is_empty());
        let imgs = vec![
            BookImage {
                text_offset: 0,
                storage_path: Some("/data/books/epub/h/images/0.png".into()),
                alt: "封面".into(),
            },
            BookImage {
                text_offset: 12,
                storage_path: None,
                alt: "pic.jpg".into(),
            },
        ];
        store.save_book_images(id, &imgs).unwrap();
        let got = store.load_book_images(id).unwrap();
        assert_eq!(got, imgs);
        // 覆盖写（去重、清空）。
        store.save_book_images(id, &[]).unwrap();
        assert!(store.load_book_images(id).unwrap().is_empty());
    }

    #[test]
    fn delete_book_removes_reading_state_and_book_from_shelf() {
        let store = Store::open_in_memory().unwrap();
        let id = store.insert_book(None, "待删除", None, None, "正文").unwrap();
        store.save_book_preferences(id, &ReaderPreferences::default()).unwrap();
        store.insert_toc_entries(id, &[("第一章".into(), 1, 0)]).unwrap();
        store.insert_bookmark(id, 0, Some("标记")).unwrap();
        store.save_view_mode(id, crate::prefs_ext::ReaderViewMode::Scroll).unwrap();
        store.delete_book(id).unwrap();
        assert!(store.list_books().unwrap().is_empty());
        assert_eq!(store.get_book_text(id).unwrap(), None);
        assert!(store.list_toc_entries(id).unwrap().is_empty());
        assert!(store.list_bookmarks(id).unwrap().is_empty());
        assert_eq!(store.load_book_preferences(id).unwrap(), None);
        assert_eq!(store.load_view_mode(id).unwrap(), crate::prefs_ext::ReaderViewMode::Paged);
    }

    #[test]
    fn repairs_legacy_epub_head_titles_and_rebases_locators_once() {
        use crate::book::BookImage;
        use crate::import::epub::{legacy_head_title_removals, map_utf16_locator};
        let store = Store::open_in_memory().unwrap();
        let old = "封面    \n\u{FFFC}\n\n\n重生1958    \n重生1958\n小鱼吃辣椒\n第一卷 第1章 重生    \n第一卷 第1章 重生\n08年的冬天。";
        let u16_at = |s: &str| old[..old.find(s).unwrap()].encode_utf16().count();
        let old_chapter = u16_at("第一卷");
        let id = store
            .insert_book_with_format(None, "旧书", None, None, old, crate::book::BookFormat::Epub)
            .unwrap();
        store
            .insert_toc_entries(
                id,
                &[
                    ("重生1958".into(), 0, 0),
                    ("第一卷 第1章 重生".into(), 1, old_chapter as i64),
                ],
            )
            .unwrap();
        store.update_progress(id, old_chapter, 50.0).unwrap();
        let mark = store
            .insert_bookmark(id, old_chapter, Some("第一卷 第1章 重生"))
            .unwrap();
        store
            .save_book_images(
                id,
                &[BookImage {
                    text_offset: 0,
                    storage_path: Some("x.png".into()),
                    alt: "封面".into(),
                }],
            )
            .unwrap();
        // A normal TXT book must not be touched.
        let txt = store.insert_book(None, "txt", None, None, "第一行    \n第一行").unwrap();

        assert_eq!(store.migrate_legacy_epub_head_titles().unwrap(), 1);
        let ranges = legacy_head_title_removals(old);
        let new = crate::import::epub::remove_utf16_ranges(old, &ranges);
        assert_eq!(store.get_book_text(id).unwrap().as_deref(), Some(new.as_str()));
        assert_eq!(store.get_book_text(txt).unwrap().as_deref(), Some("第一行    \n第一行"));
        let new_units = new.encode_utf16().count();
        let books = store.list_books().unwrap();
        let fixed = books.iter().find(|b| b.id == id).unwrap();
        assert_eq!(fixed.total_chars as usize, new_units);
        let toc = store.list_toc_entries(id).unwrap();
        assert_eq!(toc[0], ("重生1958".into(), 0, 0));
        let new_chapter = map_utf16_locator(old_chapter, &ranges);
        assert_eq!(toc[1].2 as usize, new_chapter);
        let new_u16: Vec<u16> = new.encode_utf16().collect();
        assert_eq!(String::from_utf16(&new_u16[..new_chapter]).unwrap().chars().last(), Some('\n'));
        assert!(String::from_utf16(&new_u16[new_chapter..]).unwrap().starts_with("第一卷 第1章 重生"));
        let (loc, pct) = store.get_progress(id).unwrap().unwrap();
        assert_eq!(loc, new_chapter);
        assert!((pct - new_chapter as f64 / new_units as f64 * 100.0).abs() < 1e-6);
        let marks = store.list_bookmarks(id).unwrap();
        assert_eq!(marks[0].0, mark);
        assert_eq!(marks[0].1, new_chapter);
        assert_eq!(store.load_book_images(id).unwrap()[0].text_offset, 0);
        // Idempotent / runs only once.
        assert_eq!(store.migrate_legacy_epub_head_titles().unwrap(), 0);
    }
}
