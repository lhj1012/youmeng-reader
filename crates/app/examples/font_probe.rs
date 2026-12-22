//! 验证内置 CJK 字体：用 ab_glyph 解析 `include_bytes!` 进来的字体，
//! 打印面数 / 字形数，并断言「中 文 设 置」等常用汉字都能取到非 0 glyph 且能生成 outline。
//!
//! 运行：`cargo run -p youmeng-app --example font_probe`
//! 与 app 内 `ui::theme` 使用**同一**字体文件（crates/app/assets/fonts/MiSans-Normal.ttf）。

use ab_glyph::{point, Font, FontArc, Glyph, PxScale};

const CJK_FONT: &[u8] = include_bytes!("../assets/fonts/MiSans-Normal.ttf");
const CJK_FONT_L3: &[u8] = include_bytes!("../assets/fonts/MiSans-L3.ttf");

fn main() {
    println!("embedded font bytes = {} (≈ {:.2} MiB)", CJK_FONT.len(), CJK_FONT.len() as f64 / 1048576.0);
    println!("embedded L3 font bytes = {} (≈ {:.2} MiB)", CJK_FONT_L3.len(), CJK_FONT_L3.len() as f64 / 1048576.0);

    let font = FontArc::try_from_slice(CJK_FONT).expect("ab_glyph 解析内置字体失败");
    let l3 = FontArc::try_from_slice(CJK_FONT_L3).expect("ab_glyph 解析 MiSans L3 失败");
    println!("MiSans L3 glyph_count = {}", l3.glyph_count());
    for ch in ['𠀀', '𠀁', '𠀂'] {
        assert!(l3.glyph_id(ch).0 != 0, "MiSans L3 缺少扩展字 {ch}");
        assert_eq!(font.glyph_id(ch).0, 0, "MiSans Normal 不应包含扩展字 {ch}");
    }
    // FontArc 持有单一 face；面数恒为 1（这是从 .ttc 抽出的单个 OTF face）。
    println!(
        "parsed OK: faces = 1, units_per_em = {:?}, glyph_count = {}",
        font.units_per_em(),
        font.glyph_count()
    );

    let mut all_ok = true;
    for ch in ['中', '文', '设', '置', '图', '书', '馆', '你', '好', '字', '体', '出', '过'] {
        let gid = font.glyph_id(ch);
        let outline = font.outline_glyph(Glyph {
            id: gid,
            scale: PxScale::from(48.0),
            position: point(0.0, 0.0),
        });
        let has_outline = outline.is_some();
        println!(
            "U+{:04X} '{}' -> glyph_id = {}{}",
            ch as u32,
            ch,
            gid.0,
            if has_outline { " (outline OK)" } else { " (NO OUTLINE!)" }
        );
        if gid.0 == 0 || !has_outline {
            all_ok = false;
        }
    }

    assert!(all_ok, "内置字体缺少部分汉字字形，CJK 渲染会失败");
    println!("ALL CJK GLYPHS OK");
}
