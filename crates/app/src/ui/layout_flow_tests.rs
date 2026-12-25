//! 排版流程测试：预览安装（先显示已排好的部分）、磁盘缓存命中、安装后处理。
//!
//! 这些测试直接构造 `ReaderSession` 并调用 `ui` 模块内部函数——它们从父模块私有实现
//! 出发验证「打开书籍时到底发生了什么」，而不是只测公开 API。

use super::*;

/// 无头上下文：字体在首次 `run` 之后才真正可用。
fn headless_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |_| {});
    theme::install_cjk_fonts(&ctx);
    let _ = ctx.run(Default::default(), |_| {});
    ctx
}

fn sample_text(n_paras: usize) -> String {
    let mut s = String::new();
    for i in 0..n_paras {
        s.push_str(&format!(
            "第{i}段 夜色像一块温润的墨玉，缓缓铺在城市上空，读者的手指停在屏幕边缘，翻过薄薄的一页。\n"
        ));
    }
    s
}

fn cfg_for(width: f32, height: f32) -> PageConfig {
    let prefs = ReaderPreferences::default();
    PageConfig::from_prefs(&prefs, width, height)
}

fn session_with(text: String, restore: usize) -> ReaderSession {
    let mut s = ReaderSession::new_without_scan(424_242, "测试书".to_string(), text, restore);
    s.chapter_starts = vec![0];
    s
}

/// 装好的排版要能立刻用于渲染：行高累计表、可滚高度、滚动目标、当前页都到位。
#[test]
fn install_layout_builds_metrics_and_scroll_target() {
    let mut sess = session_with(sample_text(40), 0);
    let elements = vec![
        paging::PageElement::TextRow {
            start: 0,
            end: 10,
            height: 20.0,
            indent: 0.0,
            heading: false,
        },
        paging::PageElement::TextRow {
            start: 10,
            end: 20,
            height: 20.0,
            indent: 0.0,
            heading: false,
        },
        paging::PageElement::TextRow {
            start: 20,
            end: 30,
            height: 20.0,
            indent: 0.0,
            heading: false,
        },
    ];
    let pages = vec![(0usize, 20usize), (20, 30)];
    sess.install_layout(elements, pages, cfg_for(600.0, 400.0), 21);

    assert_eq!(sess.scroll_elements.len(), 3);
    assert_eq!(sess.scroll_tops.len(), 3, "渲染虚拟化需要与元素等长的顶边表");
    assert!((sess.scroll_total_h - 60.0).abs() < 1e-3);
    assert!(sess.scroll_cfg.is_some(), "渲染要用「已应用」的排版参数");
    assert!(sess.scroll_usable_w > 0.0);
    assert_eq!(sess.page_index, 1, "locator 21 落在第二页");
    assert!(
        sess.pending_scroll.is_some(),
        "安装后必须注入一次性滚动目标（回到同一阅读位置）"
    );
}

/// 首次打开：已排好的部分立即安装（正文马上可见），但**不能**标记排版完成，
/// 否则整本排版就再也不会继续了。
#[test]
fn preview_installs_prefix_but_keeps_layout_unfinished() {
    let ctx = headless_ctx();
    let text = sample_text(400);
    let mut sess = session_with(text.clone(), 0);
    let cfg = cfg_for(640.0, 480.0);
    let arc = std::sync::Arc::new(text);
    let mut builder = paging::ProgressiveFlat::new(arc, &cfg, &sess.chapter_starts, &[]);
    // 只排一小片（budget = 0 → 至少处理一段）。
    assert!(!builder.step(&ctx, std::time::Duration::ZERO));
    sess.progressive = Some(ProgressiveLayoutJob {
        builder,
        flat_sig: [1; 13],
        page_sig: [2; 13],
        cfg_flat: cfg,
        old_locator: 0,
        usable_height: cfg.usable_height(),
        preview_installed: false,
        cache_key: 0,
    });

    sess.publish_layout_preview();

    assert!(!sess.scroll_elements.is_empty(), "预览应把已排好的行装进会话");
    assert_eq!(sess.scroll_tops.len(), sess.scroll_elements.len());
    assert!(sess.scroll_cfg.is_some());
    assert!(sess.scroll_sig.is_none(), "预览不能写入 flat 签名（否则不会再重排）");
    assert!(sess.last_layout.is_none(), "预览不能写入页签名");
    assert!(sess.progressive.is_some(), "渐进任务必须继续");
    assert!(sess.progressive.as_ref().unwrap().preview_installed);
}

/// 阅读位置在「已排好范围」之外时不做预览：否则会先显示开头，随后跳到真实位置。
#[test]
fn preview_skipped_when_restore_target_is_beyond_prefix() {
    let ctx = headless_ctx();
    let text = sample_text(400);
    let total = text.encode_utf16().count();
    let mut sess = session_with(text.clone(), total / 2);
    sess.restore_target = total / 2;
    let cfg = cfg_for(640.0, 480.0);
    let arc = std::sync::Arc::new(text);
    let mut builder = paging::ProgressiveFlat::new(arc, &cfg, &sess.chapter_starts, &[]);
    assert!(!builder.step(&ctx, std::time::Duration::ZERO));
    sess.progressive = Some(ProgressiveLayoutJob {
        builder,
        flat_sig: [1; 13],
        page_sig: [2; 13],
        cfg_flat: cfg,
        old_locator: total / 2,
        usable_height: cfg.usable_height(),
        preview_installed: false,
        cache_key: 0,
    });

    sess.publish_layout_preview();

    assert!(
        sess.scroll_elements.is_empty(),
        "位置在未排好的后半段时不应预览，实得 {} 行",
        sess.scroll_elements.len()
    );
    assert!(!sess.progressive.as_ref().unwrap().preview_installed);
}

/// 已有排版（窗口缩放重排）时绝不能预览覆盖，否则会闪回开头。
#[test]
fn preview_never_overrides_existing_layout() {
    let ctx = headless_ctx();
    let text = sample_text(200);
    let mut sess = session_with(text.clone(), 0);
    let cfg = cfg_for(640.0, 480.0);
    // 先装一份「旧排版」。
    let old = vec![paging::PageElement::TextRow {
        start: 0,
        end: 5,
        height: 18.0,
        indent: 0.0,
        heading: false,
    }];
    sess.install_layout(old, vec![(0, 5)], cfg, 0);
    let arc = std::sync::Arc::new(text);
    let mut builder = paging::ProgressiveFlat::new(arc, &cfg, &sess.chapter_starts, &[]);
    assert!(!builder.step(&ctx, std::time::Duration::ZERO));
    sess.progressive = Some(ProgressiveLayoutJob {
        builder,
        flat_sig: [3; 13],
        page_sig: [4; 13],
        cfg_flat: cfg,
        old_locator: 0,
        usable_height: cfg.usable_height(),
        preview_installed: false,
        cache_key: 0,
    });

    sess.publish_layout_preview();

    assert_eq!(sess.scroll_elements.len(), 1, "旧排版必须原样保留");
    assert!(!sess.progressive.as_ref().unwrap().preview_installed);
}

/// 缓存命中：同样的书 + 同样的排版参数 + 同样的窗口尺寸，直接装缓存，不再整书整形。
#[test]
fn layout_cache_hit_installs_without_progressive_job() {
    let ctx = headless_ctx();
    let text = sample_text(60);
    let mut sess = session_with(text.clone(), 0);
    let prefs = ReaderPreferences::default();
    let (width, height) = (720.0f32, 520.0f32);

    // 重放 ensure_layout_debounced 里的签名计算，构造同一把 key。
    let al = match prefs.text_alignment {
        youmeng_core::settings::TextAlignment::Left => 0u32,
        youmeng_core::settings::TextAlignment::Justify => 1u32,
    };
    let cfg_flat = PageConfig::from_prefs(&prefs, width, 1000.0);
    let cfg_page = PageConfig::from_prefs(&prefs, width, height);
    let flat_sig = layout_sig(&cfg_flat, width, 1000.0, al, font_layout_key(&prefs));
    let page_sig = layout_sig(&cfg_page, width, height, al, font_layout_key(&prefs));
    let key = layout_cache::key(
        sess.book_id,
        &flat_sig,
        &page_sig,
        sess.units.len(),
        layout_cache::text_fingerprint(&text),
    );
    // 「上次排版」的结果：故意用可识别的 3 行 / 1 页。
    let cached = vec![
        paging::PageElement::TextRow {
            start: 0,
            end: 11,
            height: 28.0,
            indent: 0.0,
            heading: true,
        },
        paging::PageElement::TextRow {
            start: 11,
            end: 22,
            height: 28.0,
            indent: 0.0,
            heading: false,
        },
        paging::PageElement::TextRow {
            start: 22,
            end: 33,
            height: 28.0,
            indent: 0.0,
            heading: false,
        },
    ];
    let dir = layout_cache::cache_dir(&cache_root());
    layout_cache::store_to(&dir, key, &cached, &[(0, 33)]);

    sess.ensure_layout_debounced(&ctx, &prefs, width, height);
    // 首次打开不再等 160ms 防抖（直接登记并请求重绘），下一帧开始排。
    sess.ensure_layout_debounced(&ctx, &prefs, width, height);

    let hit = sess.scroll_elements.len() == 3;
    assert!(
        hit,
        "应命中缓存并直接装 3 行，实得 {} 行（progressive={}）",
        sess.scroll_elements.len(),
        sess.progressive.is_some()
    );
    assert!(sess.progressive.is_none(), "缓存命中不应再启动整书整形");
    assert_eq!(sess.scroll_sig, Some(flat_sig), "命中后要标记排版已完成");
    assert_eq!(sess.last_layout, Some(page_sig));
    assert_eq!(sess.pages.len(), 1);

    // 清理测试写入的缓存文件（避免污染真实缓存目录）。
    let _ = std::fs::remove_file(dir.join(format!("{key:016x}.bin")));
}

/// 正文变了一点点（指纹不同）就必须重新排版，不能复用旧缓存。
#[test]
fn layout_cache_key_changes_with_text() {
    let prefs = ReaderPreferences::default();
    let cfg_flat = PageConfig::from_prefs(&prefs, 720.0, 1000.0);
    let cfg_page = PageConfig::from_prefs(&prefs, 720.0, 520.0);
    let flat_sig = layout_sig(&cfg_flat, 720.0, 1000.0, 0, 1);
    let page_sig = layout_sig(&cfg_page, 720.0, 520.0, 0, 1);
    let a = "第一章 夜色像温润的墨玉";
    let b = "第一章 夜色像温润的墨玉。";
    let k1 = layout_cache::key(1, &flat_sig, &page_sig, a.encode_utf16().count(), layout_cache::text_fingerprint(a));
    let k2 = layout_cache::key(1, &flat_sig, &page_sig, b.encode_utf16().count(), layout_cache::text_fingerprint(b));
    assert_ne!(k1, k2);
    // 窗口尺寸变了也要换 key。
    let cfg_wide = PageConfig::from_prefs(&prefs, 900.0, 1000.0);
    let flat_wide = layout_sig(&cfg_wide, 900.0, 1000.0, 0, 1);
    let k3 = layout_cache::key(1, &flat_wide, &page_sig, a.encode_utf16().count(), layout_cache::text_fingerprint(a));
    assert_ne!(k1, k3);
}
