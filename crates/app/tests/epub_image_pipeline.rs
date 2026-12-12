//! 端到端（无 GUI）验证 EPUB 图片资产：构造含 1 张 PNG 的最小 EPUB → core 导入落盘 →
//! app 的 `image_util` 从落盘路径解码为**非空 RGBA / ColorImage**，证明“落盘 → 可显示”。

use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;

use youmeng_app::image_util;

/// 1x1 RGB 红色 PNG（69 字节）。
const TINY_PNG: [u8; 69] = [
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 184, 163, 161, 1, 0, 3,
    16, 1, 45, 46, 142, 37, 218, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn build_epub_with_png() -> Vec<u8> {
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
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>图册</dc:title></metadata>
  <manifest>
    <item id="c1" href="chap1.xhtml" media-type="application/xhtml+xml"/>
    <item id="img" href="images/red.png" media-type="image/png"/>
  </manifest>
  <spine><itemref idref="c1"/></spine>
</package>"#
            .as_bytes(),
    );
    put(
        "OEBPS/chap1.xhtml",
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1>带图</h1>\
         <p>正文。</p><img src=\"images/red.png\" alt=\"红点\"/></body></html>"
            .as_bytes(),
    );
    put("OEBPS/images/red.png", &TINY_PNG);
    zw.finish().unwrap().into_inner()
}

#[test]
fn epub_image_falls_to_disk_and_decodes_to_nonempty_texture_data() {
    let bytes = build_epub_with_png();
    let dir = std::env::temp_dir().join(format!("youmeng_e2e_epub_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let imp = youmeng_core::import::import_epub_bytes(&bytes, "pic.epub", &dir).unwrap();
    assert!(!imp.images.is_empty(), "应解析到插图引用");
    let storage = imp.images[0]
        .storage_path
        .as_deref()
        .expect("插图应已落盘");
    assert!(std::path::Path::new(storage).is_file(), "落盘文件不存在");

    // 通过 app 的解码路径读成非空 RGBA / ColorImage（等价于可上传 texture）。
    let (w, h, rgba) = image_util::decode_image_rgba(storage).unwrap();
    assert!(w > 0 && h > 0);
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    let img = image_util::color_image_from_rgba(w, h, &rgba);
    assert!(!img.pixels.is_empty(), "ColorImage 像素不应为空");

    let _ = std::fs::remove_dir_all(&dir);
}
