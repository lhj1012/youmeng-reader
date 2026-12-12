//! 阶段 2 探针：构造一份「45 字段全部非默认」的 `ReaderPreferences`，经 `reader_preferences`
//! 表（逐本）序列化存盘再读回，逐字段断言全等，打印「45/45 设置项持久化一致」。
//!
//! 运行：`cargo run -p youmeng-app --example settings_probe`

use youmeng_core::settings::ReaderPreferences;
use youmeng_core::store::Store;

fn main() -> anyhow::Result<()> {
    // 用内存库即可验证「序列化→存表→读回」的完整链路。
    let store = Store::open_in_memory()?;
    let item_id = store.insert_book(None, "设置探针", None, None, "正文用于建行")?;

    let original = ReaderPreferences::sample_all_non_default();
    store.save_book_preferences(item_id, &original)?;
    let loaded = store
        .load_book_preferences(item_id)?
        .ok_or_else(|| anyhow::anyhow!("读回失败：无记录"))?;

    // 整份相等。
    assert_eq!(original, loaded, "整体 round-trip 必须相等");

    // 逐字段比对 JSON，统计一致数。
    let a = serde_json::to_value(&original)?;
    let b = serde_json::to_value(&loaded)?;
    let obj_a = a.as_object().expect("原始应为对象");
    let obj_b = b.as_object().expect("读回应为对象");

    let total = obj_a.len();
    let mut consistent = 0usize;
    for (k, va) in obj_a {
        let vb = obj_b
            .get(k)
            .ok_or_else(|| anyhow::anyhow!("读回缺少字段 {k}"))?;
        if va == vb {
            consistent += 1;
        } else {
            println!("[!] 字段 {k} 不一致: 原始={va} 读回={vb}");
        }
    }

    // 确认是 45 个字段。
    assert_eq!(total, 45, "字段总数应为 45");

    println!("=== Youmeng Reader settings_probe ===");
    println!("字段总数: {total}");
    println!("持久化一致: {consistent}/{total}");
    if consistent == total {
        println!("{consistent}/{total} 设置项持久化一致");
    } else {
        anyhow::bail!("仅有 {consistent}/{total} 设置项一致，未达标");
    }
    Ok(())
}
