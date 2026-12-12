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
use sha2::{Digest, Sha256};

use crate::book::{Book, Collection};
use crate::settings::ReaderPreferences;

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
    id INTEGER PRIMARY KEY CHECK (id = 1),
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
        let total_chars = content.encode_utf16().count() as i64;
        let ts = now();
        self.conn.execute(
            "INSERT INTO content_items (collection_id, title, author, format, source_path, total_chars, created_at, updated_at)
             VALUES (?1, ?2, ?3, 'txt', ?4, ?5, ?6, ?6)",
            params![collection_id, title, author, source_path, total_chars, ts],
        )?;
        let item_id = self.conn.last_insert_rowid();
        let sha = sha256_hex(content.as_bytes());
        self.conn.execute(
            "INSERT INTO content_documents (item_id, content, sha256, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![item_id, content, sha, ts],
        )?;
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

    // ---------- preferences ----------

    /// 将整个 `ReaderPreferences` 序列化为 JSON 存到单行表。
    pub fn save_preferences(&self, prefs: &ReaderPreferences) -> Result<()> {
        let json = serde_json::to_string(prefs)?;
        self.conn.execute(
            "INSERT INTO reader_preferences (id, json) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET json = excluded.json",
            params![json],
        )?;
        Ok(())
    }

    pub fn load_preferences(&self) -> Result<ReaderPreferences> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT json FROM reader_preferences WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        match json {
            Some(j) => Ok(serde_json::from_str(&j)?),
            None => Ok(ReaderPreferences::default()),
        }
    }

    // ---------- app_settings ----------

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
        self.conn.execute(
            "DELETE FROM toc_entries WHERE item_id = ?1",
            params![item_id],
        )?;
        let mut stmt = self.conn.prepare(
            "INSERT INTO toc_entries (item_id, title, level, locator) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (title, level, locator) in entries {
            stmt.execute(params![item_id, title, level, locator])?;
        }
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
}
