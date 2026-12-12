//! `epub_probe`：构造一份最小 EPUB（nav + 2 章 + 加粗/斜体 + 图片引用），
//! 落盘后走 `import_epub_file`，打印书目、章节、样式区间与图片统计。
//!
//! 运行：`cargo run --example epub_probe -p youmeng-core`

use std::io::{Cursor, Write};

use youmeng_core::import::import_epub_file;
use zip::write::SimpleFileOptions;

fn build_epub() -> Vec<u8> {
    let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = SimpleFileOptions::default();
    let mut put = |name: &str, data: &str| {
        zw.start_file(name, opt).unwrap();
        zw.write_all(data.as_bytes()).unwrap();
    };
    put(
        "META-INF/container.xml",
        r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
    );
    put(
        "OEBPS/content.opf",
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>风起长安</dc:title>
    <dc:creator>无名氏</dc:creator>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="c1" href="text/chap1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="text/chap2.xhtml" media-type="application/xhtml+xml"/>
    <item id="cover" href="images/cover.png" media-type="image/png"/>
  </manifest>
  <spine>
    <itemref idref="c1"/>
    <itemref idref="c2"/>
  </spine>
</package>"#,
    );
    put(
        "OEBPS/nav.xhtml",
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<body><nav epub:type="toc"><ol>
  <li><a href="text/chap1.xhtml">第一章 入城</a></li>
  <li><a href="text/chap2.xhtml">第二章 夜宴</a></li>
</ol></nav></body></html>"#,
    );
    put(
        "OEBPS/text/chap1.xhtml",
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>第一章 入城</h1>
<p>长安城的雪下了一夜，青石板上覆着薄薄的一层白。</p>
<p>少年牵着马，穿过 <b>朱雀门</b>，衣袂上落满了 <i>细碎的雪</i>。</p>
<img src="../images/cover.png" alt="cover"/>
</body></html>"#,
    );
    put(
        "OEBPS/text/chap2.xhtml",
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>第二章 夜宴</h1>
<p>华灯初上，觥筹交错，他在人群中一眼认出了她。</p>
</body></html>"#,
    );
    zw.finish().unwrap().into_inner()
}

fn main() {
    println!("=== youmeng-core epub_probe ===");
    let dir = std::env::temp_dir().join("youmeng_epub_probe");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");

    let bytes = build_epub();
    let path = dir.join("sample.epub");
    std::fs::write(&path, &bytes).expect("写出 epub");

    let imp = match import_epub_file(&path, &dir) {
        Ok(v) => v,
        Err(e) => {
            println!("EPUB 导入失败: {e}");
            return;
        }
    };
    println!("书名            : {}", imp.title);
    println!("作者            : {:?}", imp.author);
    println!("源文件字节      : {}", bytes.len());
    println!("spine 文档数    : {}", imp.manifest.spine_count);
    println!("normalized 长度 : {} 码元", imp.normalized_character_length);
    println!("章节数          : {}", imp.chapters.len());
    println!("样式区间数      : {}", imp.style_runs.len());
    println!("图片引用数      : {}", imp.images.len());
    println!("落盘目录        : {}", imp.output_dir.display());
    println!("章节：");
    for c in &imp.chapters {
        println!("  - [level {}] 偏移 {:<6} 《{}》", c.level, c.start_char_offset, c.title);
    }
    println!("样式区间（前 6 条）：");
    for r in imp.style_runs.iter().take(6) {
        let head = match r.heading {
            Some(n) => format!("h{n}"),
            None => "-".to_string(),
        };
        println!(
            "  [{:>4}..{:>4}) bold={} italic={} heading={}",
            r.start_char_offset, r.end_char_offset, r.bold, r.italic, head
        );
    }
    println!("图片：");
    for i in &imp.images {
        println!("  {} -> {}", i.src, i.resolved_path);
    }
    println!("正文片段：{}", &imp.normalized_text.chars().take(40).collect::<String>());
    println!("=== done ===");
}
