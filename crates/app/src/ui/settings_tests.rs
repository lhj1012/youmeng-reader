//! 阶段 2 app 层测试：设置改动后重排保持 offset、45 字段经 store 持久化一致、
//! app KV（主题 / 按键 / autoRead / 本书模式）存取。
//!
//! 通过 `ui` 模块内的 `#[cfg(test)] mod settings_tests;` 编入二进制测试。

use egui::{Context, FontData, FontDefinitions, FontFamily};

use youmeng_core::prefs_ext::{AutoReadPreferences, ReaderCommand, ReaderViewMode};
use youmeng_core::settings::{ReaderPreferences, ThemeMode};
use youmeng_core::store::Store;

use super::{font_layout_key, paging, ReaderSession};

#[test]
fn changing_font_identity_forces_layout_invalidation() {
    let mut prefs = ReaderPreferences::default();
    let before = font_layout_key(&prefs);
    prefs.font_id = Some("ImportedCJK.ttf".to_string());
    assert_ne!(before, font_layout_key(&prefs));
}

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
    // 统一滚动布局后 current_locator 由滚动偏移换算：把偏移同步到中间页起点。
    sess.scroll_offset = sess.scroll_y_for_locator(sess.pages[mid].0);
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

    /// 设置滑条 / 窗口缩放：新排版签名先等待防抖窗口，稳定后才真正重排；
    /// 等待期间沿用已应用的旧排版参数（渲染不会错位）。
    #[test]
    fn debounced_layout_waits_until_settled() {
        let ctx = ctx_with_cjk();
        let text = long_text();
        let mut sess = ReaderSession::new(1, "防抖".to_string(), text, 0);
        let prefs = ReaderPreferences::default();
        // 首次排版走时间片渐进：循环模拟真实帧间隔，直到排版完成。
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            sess.ensure_layout_debounced(&ctx, &prefs, 700.0, 520.0);
            if !sess.pages.is_empty() {
                break;
            }
        }
        assert!(!sess.pages.is_empty());
        let applied_size = sess.scroll_cfg.expect("应已应用排版参数").font_size;
        assert_eq!(applied_size, prefs.font_size);
        let pages_before = sess.page_count();

        // 改字号：第一次调用只登记待重排，不阻塞当前帧。
        let mut bigger = prefs.clone();
        bigger.font_size = 26.0;
        sess.ensure_layout_debounced(&ctx, &bigger, 700.0, 520.0);
        assert_eq!(
            sess.scroll_cfg.unwrap().font_size,
            applied_size,
            "防抖窗口内应保持旧排版，不能每帧整书重排"
        );
        assert_eq!(sess.page_count(), pages_before);

        // 等待超过 160ms 后再进帧：新签名稳定 → 渐进重排直到应用新字号。
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            sess.ensure_layout_debounced(&ctx, &bigger, 700.0, 520.0);
            if sess.scroll_cfg.map(|c| c.font_size) == Some(26.0) {
                break;
            }
        }
        assert_eq!(sess.scroll_cfg.unwrap().font_size, 26.0);
        assert!(
            sess.page_count() >= pages_before,
            "字号变大后页数不应减少：{} → {}",
            pages_before,
            sess.page_count()
        );
    }

/// 回归：拖动窗口时宽度不断变化，**不能**每次都重启整书整形。
    /// 旧实现每次宽度变化都会新建渐进任务，导致窗口持续重绘（闪烁）且排版永远完不成。
#[test]
fn continuous_width_change_does_not_restart_progressive_layout() {
        let ctx = ctx_with_cjk();
        let text = long_text();
        let mut sess = ReaderSession::new(1, "拖动".to_string(), text, 0);
        let prefs = ReaderPreferences::default();
        // 先完成一次排版。
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            sess.ensure_layout_debounced(&ctx, &prefs, 700.0, 520.0);
            if !sess.pages.is_empty() {
                break;
            }
        }
        assert!(!sess.pages.is_empty());

        // 模拟拖动：宽度每次都变。观察渐进任务被重建的次数。
        let mut seen_job_ids = std::collections::HashSet::new();
        let mut widths = 700.0;
        for _ in 0..12 {
            widths += 8.0;
            std::thread::sleep(std::time::Duration::from_millis(25));
            sess.ensure_layout_debounced(&ctx, &prefs, widths, 520.0);
            if let Some(job) = sess.progressive.as_ref() {
                seen_job_ids.insert(job.flat_sig);
            }
        }
        assert!(
            seen_job_ids.len() <= 2,
            "拖动过程中不应反复重启整书整形，实际重启了 {} 次",
            seen_job_ids.len()
        );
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
