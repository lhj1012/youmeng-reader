//! 阶段 4：EPUB 插图「行内混排」排版验收测试。
//!
//! 构造含 2 张图片的最小 EPUB（内存），图片 offset 分别落在正文中段与后段，
//! 断言分页/排版产出的元素序列里：
//!   1) 每个 ImageBlock 都夹在「其 text_offset 之前的 TextRow」与「之后的 TextRow」之间
//!      （图片在正文中间，不是统一排在文本末尾）；
//!   2) 任何一页都没有把一张图片拆开（每个 image_index 恰好在唯一一页出现一次）；
//!   3) 占位符 `\u{FFFC}` 不产生额外可见字符宽度。

use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;

use youmeng_app::ui::paging::{
    layout_all, paginate_measured_blocks, visible_text_width, PageConfig, PageElement,
};

/// 1x1 RGB 红色 PNG（69 字节）。
const TINY_PNG: [u8; 69] = [
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 184, 163, 161, 1, 0, 3,
    16, 1, 45, 46, 142, 37, 218, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn para(sentence: &str, n: usize) -> String {
    format!("<p>{}</p>", sentence.repeat(n))
}

/// 构造含 2 张图片的 EPUB：图片 A 在正文中段，图片 B 在后段，B 之后还有文本。
fn build_epub_two_images() -> Vec<u8> {
    let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = SimpleFileOptions::default();
    let mut put = |name: &str, data: &[u8]| {
        zw.start_file(name, opt).unwrap();
        zw.write_all(data).unwrap();
    };
    put(
        "META-INF/container.xml",
        br#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
    );
    put(
        "OEBPS/content.opf",
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Picture Book</dc:title></metadata>
  <manifest>
    <item id="c1" href="chap1.xhtml" media-type="application/xhtml+xml"/>
    <item id="ia" href="images/a.png" media-type="image/png"/>
    <item id="ib" href="images/b.png" media-type="image/png"/>
  </manifest>
  <spine><itemref idref="c1"/></spine>
</package>"#
            .as_bytes(),
    );

    // 图片 A 在「中段」：前面 6 段，后面还有 6 段；图片 B 在「后段」：后面还有 4 段。
    let body = format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body>\
         <h1>Picture Book</h1>\
         {}<img src=\"images/a.png\" alt=\"fig A\"/>{}<img src=\"images/b.png\" alt=\"fig B\"/>{}<!--tail-->\
         </body></html>",
        para("The quick brown fox jumps over the lazy dog. ", 8),
        para("Lorem ipsum dolor sit amet, consectetur adipiscing elit. ", 8),
        para("Sphinx of black quartz, judge my vow, and pack my box. ", 6),
    );
    put("OEBPS/chap1.xhtml", body.as_bytes());
    put("OEBPS/images/a.png", &TINY_PNG);
    put("OEBPS/images/b.png", &TINY_PNG);
    zw.finish().unwrap().into_inner()
}

fn tall_cfg() -> PageConfig {
    PageConfig {
        page_width: 520.0,
        page_height: 100_000.0, // 足够高 → 整本书一页，便于观察元素顺序
        font_size: 16.0,
        line_height: 1.3,
        paragraph_spacing: 4.0,
        first_line_indent: 0.0,
        padding_left: 20.0,
        padding_right: 20.0,
        padding_top: 20.0,
        padding_bottom: 20.0,
        letter_spacing: 0.0,
    }
}

fn small_cfg() -> PageConfig {
    PageConfig {
        page_height: 320.0,
        ..tall_cfg()
    }
}

struct Fixtures {
    text: String,
    /// 两张图片的 (image_index, text_offset)。
    images: Vec<(usize, usize)>,
}

fn import_fixture() -> Fixtures {
    let bytes = build_epub_two_images();
    let dir = std::env::temp_dir().join(format!("youmeng_stage4_inline_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let imp = youmeng_core::import::import_epub_bytes(&bytes, "pics.epub", &dir).unwrap();
    assert_eq!(imp.images.len(), 2, "应解析到 2 处图片引用");
    assert!(
        imp.normalized_text.matches('\u{FFFC}').count() >= 2,
        "正文应含至少 2 个图片占位符"
    );
    let images = imp
        .images
        .iter()
        .enumerate()
        .map(|(i, img)| (i, img.text_offset))
        .collect();
    Fixtures {
        text: imp.normalized_text,
        images,
    }
}

/// 每个 ImageBlock：其索引位置位于对应 text_offset 的 TextRow 之后、下一段 TextRow 之前。
fn assert_images_flow_within_text(pages: &[youmeng_app::ui::paging::PageLayout], fx: &Fixtures) {
    // 展平成 (page_idx, elem_idx, elem) 便于跨页定位。
    let mut flat: Vec<(usize, usize, PageElement)> = Vec::new();
    for (pi, p) in pages.iter().enumerate() {
        for (ei, e) in p.elements.iter().enumerate() {
            flat.push((pi, ei, e.clone()));
        }
    }

    for &(image_index, offset) in &fx.images {
        // 找到该图片块。
        let k = flat
            .iter()
            .position(|(_, _, e)| matches!(e, PageElement::ImageBlock { image_index: ii, .. } if *ii == image_index))
            .unwrap_or_else(|| panic!("图片 {image_index} 未出现在任何页元素中"));

        // 之前必须有 TextRow 且其 end <= offset。
        let before_ok = flat[..k].iter().rev().find_map(|(_, _, e)| match e {
            PageElement::TextRow { end, .. } => Some(*end),
            _ => None,
        });
        let before_end = before_ok.unwrap_or_else(|| panic!("图片 {image_index} 之前没有任何文本行"));
        assert!(
            before_end <= offset,
            "图片 {image_index} 之前的文本行 end={before_end} 应 <= text_offset={offset}"
        );

        // 之后必须有 TextRow 且其 start >= offset。
        let after_start = flat[k + 1..]
            .iter()
            .find_map(|(_, _, e)| match e {
                PageElement::TextRow { start, .. } => Some(*start),
                _ => None,
            })
            .unwrap_or_else(|| panic!("图片 {image_index} 之后没有任何文本行（说明被排到了末尾）"));
        assert!(
            after_start >= offset,
            "图片 {image_index} 之后的文本行 start={after_start} 应 >= text_offset={offset}"
        );

        // 相邻守卫：紧邻的前/后元素当为文本行时也须满足顺序。
        if let Some((_, _, PageElement::TextRow { end, .. })) = flat.get(k.wrapping_sub(1)) {
            assert!(*end <= offset, "图片 {image_index} 紧邻前文本行 end 应 <= offset");
        }
        if let Some((_, _, PageElement::TextRow { start, .. })) = flat.get(k + 1) {
            assert!(*start >= offset, "图片 {image_index} 紧邻后文本行 start 应 >= offset");
        }
    }
}

#[test]
fn inline_images_sit_between_text_rows() {
    let ctx = youmeng_app::ui::paging::headless_context();
    let fx = import_fixture();
    let total = fx.text.encode_utf16().count();
    for &(i, off) in &fx.images {
        assert!(off > 0 && off < total, "图片 {i} offset={off} 应落在正文内部");
    }
    // 两张图分别在中段/后段（后段之后仍有文本）——保证不是“末尾追加”。
    assert!(fx.images[1].1 > fx.images[0].1, "第二张图应在第一张之后");

    let specs: Vec<youmeng_app::ui::paging::ImageSpec> = fx
        .images
        .iter()
        .enumerate()
        .map(|(k, &(index, text_offset))| {
            // 人为给大像素尺寸，检验缩放/上限与分页；production 由 image_dimensions 提供。
            let px = if k == 0 { (400, 300) } else { (800, 1400) };
            youmeng_app::ui::paging::ImageSpec {
                index,
                text_offset,
                px: Some(px),
            }
        })
        .collect();

    // 1) 整本一页：观察完整元素顺序（打印 dump）。
    let pages_all = paginate_measured_blocks(&ctx, &fx.text, &tall_cfg(), &[], &specs);
    assert_eq!(pages_all.len(), 1, "超高页应折成单页");
    assert_images_flow_within_text(&pages_all, &fx);

    println!("\n===== 布局 dump（整本单页，含图页元素序列）=====");
    for (i, e) in pages_all[0].elements.iter().enumerate() {
        match e {
            PageElement::TextRow { start, end, height, indent, heading } => println!(
                "[{i:>3}] TextRow(start={start}, end={end}, h={height:.1}, indent={indent:.1}, heading={heading})"
            ),
            PageElement::ImageBlock {
                image_index,
                height,
                width,
            } => println!(
                "[{i:>3}] ImageBlock(index={image_index}, h={height:.1}, w={width:.1})"
            ),
        }
    }
    println!("===== dump 结束 =====\n");

    // 打印其中一段含图窗口，聚焦“图片夹在中间”。
    let first_img_pos = pages_all[0]
        .elements
        .iter()
        .position(|e| e.is_image())
        .unwrap();
    println!("----- 第一张图片前后 3 个元素（证明行内混排）-----");
    let lo = first_img_pos.saturating_sub(3);
    let hi = (first_img_pos + 4).min(pages_all[0].elements.len());
    for i in lo..hi {
        match &pages_all[0].elements[i] {
            PageElement::TextRow { start, end, height, indent, heading } => println!(
                "[{i:>3}] TextRow(start={start}, end={end}, h={height:.1}, indent={indent:.1}, heading={heading})"
            ),
            PageElement::ImageBlock {
                image_index,
                height,
                width,
            } => println!(
                "[{i:>3}] ImageBlock(index={image_index}, h={height:.1}, w={width:.1})  <== 图"
            ),
        }
    }
    println!();

    // 2) 小页：检验分页后每张图仍整体属于唯一一页（不切割），且页区间连续。
    let pages = paginate_measured_blocks(&ctx, &fx.text, &small_cfg(), &[], &specs);
    assert!(pages.len() > 1, "小页应分多页，实得 {}", pages.len());

    let mut seen: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for p in &pages {
        for e in &p.elements {
            if let PageElement::ImageBlock { image_index, .. } = e {
                *seen.entry(*image_index).or_insert(0) += 1;
            }
        }
    }
    for &(index, _) in &fx.images {
        assert_eq!(
            seen.get(&index).copied().unwrap_or(0),
            1,
            "图片 {index} 必须且只能在唯一一页出现一次（不得被拆分/复制）"
        );
    }
    // 页区间连续、覆盖全文。
    assert_eq!(pages.first().unwrap().start, 0);
    assert_eq!(pages.last().unwrap().end, total);
    let mut prev = 0usize;
    for p in &pages {
        assert_eq!(p.start, prev, "页区间必须连续");
        assert!(p.end > p.start, "页必须非空");
        prev = p.end;
    }

    // 3) 占位符不产生额外可见宽度。
    let cfg = tall_cfg();
    let plain = visible_text_width(&ctx, &cfg, "AB");
    let with_ph = visible_text_width(&ctx, &cfg, "A\u{FFFC}B");
    assert!(
        (plain - with_ph).abs() < 0.01,
        "占位符不应产生额外可见宽度: plain={plain}, with={with_ph}"
    );

    // 4) 滚动模式同源扁平序列也必须包含图片且顺序正确（不跳过图片）。
    let flat = layout_all(&ctx, &fx.text, &tall_cfg(), &[], &specs);
    assert!(
        flat.iter().filter(|e| e.is_image()).count() == 2,
        "滚动模式的扁平元素序列应包含 2 个图片块"
    );
    let first_img_flat = flat.iter().position(|e| e.is_image()).unwrap();
    assert!(
        flat[..first_img_flat]
            .iter()
            .any(|e| matches!(e, PageElement::TextRow { .. })),
        "滚动模式图片前应有文本行（行内混排）"
    );
    assert!(
        flat[first_img_flat + 1..]
            .iter()
            .any(|e| matches!(e, PageElement::TextRow { .. })),
        "滚动模式图片后应有文本行"
    );
}
