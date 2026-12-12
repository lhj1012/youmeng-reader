//! 阶段 2 app 层测试：设置改动后重排保持 offset、45 字段经 store 持久化一致、
//! app KV（主题 / 按键 / autoRead / 本书模式）存取。
//!
//! 通过 `ui` 模块内的 `#[cfg(test)] mod settings_tests;` 编入二进制测试。

use egui::{Context, FontData, FontDefinitions, FontFamily};

use youmeng_core::prefs_ext::{AutoReadPreferences, ReaderCommand, ReaderViewMode};
use youmeng_core::settings::{ReaderPreferences, ThemeMode};
use youmeng_core::store::Store;

use super::{paging, ReaderSession};

fn ctx_with_cjk() -> Context {
    let ctx = Context::default();
    let mut defs = FontDefinitions::default();
    for path in [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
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

fn long_text() -> String {
    let mut t = String::new();
    for i in 0..30 {
        t.push_str(&format!("第{}章 测试\n", i + 1));
        for _ in 0..25 {
            t.push_str("夜色像一块温润的墨玉，缓缓铺在城市上空，读者的手指停在屏幕边缘。\n");
        }
    }
    t
}

#[test]
fn relayout_after_font_size_change_preserves_offset() {
    let ctx = ctx_with_cjk();
    let text = long_text();
    let mut sess = ReaderSession::new(1, "测试书".to_string(), text.clone(), 0);

    let prefs_before = ReaderPreferences::default();
    sess.ensure_measured(&ctx, &prefs_before, 700.0, 520.0);
    assert!(sess.page_count() > 3, "应分多页");

    // 跳到中间某页，记录其 UTF-16 起始偏移。
    let mid = sess.page_count() / 2;
    sess.page_index = mid;
    let old_loc = sess.current_locator();
    assert!(old_loc > 0, "中间页起始偏移应 > 0");

    // 改字号后重排。
    let mut prefs_after = prefs_before.clone();
    prefs_after.font_size = 26.0;
    sess.ensure_measured(&ctx, &prefs_after, 700.0, 520.0);

    // 重排后当前页必须仍然“包含”旧 offset（阅读位置不丢）。
    let (s, e) = sess.pages[sess.page_index];
    assert!(
        s <= old_loc && old_loc < e,
        "重排后 page=[{s},{e}) 应包含旧 offset {old_loc}"
    );
    assert_eq!(paging::page_index_for_locator(&sess.pages, old_loc), sess.page_index);
}

#[test]
fn forty_five_fields_roundtrip_via_store() {
    let store = Store::open_in_memory().unwrap();
    let book = store.insert_book(None, "书", None, None, "正文").unwrap();

    let p = ReaderPreferences::sample_all_non_default();
    // 45 字段键数校验。
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(v.as_object().unwrap().len(), 45);

    store.save_book_preferences(book, &p).unwrap();
    let back = store.load_book_preferences(book).unwrap().unwrap();
    assert_eq!(p, back, "45 字段逐本持久化 round-trip 必须全等");

    // 逐字段核对 JSON 值相等，计数应为 45/45。
    let a = serde_json::to_value(&p).unwrap();
    let b = serde_json::to_value(&back).unwrap();
    let obj_a = a.as_object().unwrap();
    let obj_b = b.as_object().unwrap();
    let mut equal = 0;
    for (k, va) in obj_a {
        assert_eq!(Some(va), obj_b.get(k), "字段 {k} 持久化后不一致");
        equal += 1;
    }
    assert_eq!(equal, 45);
}

#[test]
fn app_kv_theme_bindings_autoread_via_store() {
    let store = Store::open_in_memory().unwrap();

    // 应用主题。
    assert_eq!(store.load_app_theme().unwrap(), ThemeMode::System);
    store.save_app_theme(ThemeMode::Dark).unwrap();
    assert_eq!(store.load_app_theme().unwrap(), ThemeMode::Dark);

    // 按键绑定。
    let mut b = store.load_input_bindings().unwrap();
    b.set(ReaderCommand::NextPage, "D");
    b.set(ReaderCommand::OpenToc, "O");
    store.save_input_bindings(&b).unwrap();
    let b2 = store.load_input_bindings().unwrap();
    assert_eq!(b2.binding(ReaderCommand::NextPage), "D");
    assert_eq!(b2.binding(ReaderCommand::OpenToc), "O");

    // AutoRead。
    let a = AutoReadPreferences {
        vertical_speed: 77,
        page_interval_seconds: 9,
    };
    store.save_auto_read(&a).unwrap();
    assert_eq!(store.load_auto_read().unwrap(), a);

    // 本书阅读模式。
    let id = store.insert_book(None, "B", None, None, "x").unwrap();
    store.save_view_mode(id, ReaderViewMode::Scroll).unwrap();
    assert_eq!(store.load_view_mode(id).unwrap(), ReaderViewMode::Scroll);
}
