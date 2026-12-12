//! PDF 探针（无头验证）：生成/打开一个 PDF → MuPDF 渲染第 1 页 → 打印页数/尺寸/像素比例，
//! 并把渲染结果保存为 PNG（`/tmp/pdf_page0.png`）以便用 `file` 核验。
//!
//! 运行：`cargo run --release --features pdf -p youmeng-app --example pdf_probe`
//! 或指定现成 PDF：`... --example pdf_probe -- /path/to/file.pdf`
//!
//! 默认生成的是一份**含中文**的最小 PDF：使用 Type0/CIDFont（STSony-Light + UniGB-UCS2-H，
//! 不内嵌字形），中文回退由 MuPDF 的 `system-fonts`（fontconfig）提供；本机装有
//! Noto Sans CJK SC，因此可正确渲染中文。

use std::path::{Path, PathBuf};

use youmeng_app::pdf::PdfDoc;

/// 把若干对象拼成带 xref 的合法 PDF。
fn assemble_pdf(objects: &[String]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, body).as_bytes());
    }
    let xref_off = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref_off
        )
        .as_bytes(),
    );
    out
}

/// 生成一份含中文的最小 PDF（Type0/CIDFont，非内嵌字形，依赖 system-fonts 回退）。
fn write_min_cjk_pdf(path: &Path) -> std::io::Result<()> {
    // "你好，世界！" 的 UTF-16BE 十六进制。
    let hex = "4F60597DFF0C4E16754CFF01";
    let content = format!("BT /F1 36 Tf 72 700 Td <{hex}> Tj ET");
    let objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len() + 1,
            content
        ),
        "<< /Type /Font /Subtype /Type0 /BaseFont /STSong-Light \
         /Encoding /UniGB-UCS2-H /DescendantFonts [6 0 R] >>"
            .to_string(),
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /STSong-Light \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 2 >> \
         /FontDescriptor 7 0 R /DW 1000 >>"
            .to_string(),
        "<< /Type /FontDescriptor /FontName /STSong-Light /Flags 4 \
         /FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 880 /Descent -120 \
         /CapHeight 880 /StemV 93 >>"
            .to_string(),
    ];
    std::fs::write(path, assemble_pdf(&objects))
}

fn print_and_save(doc: &PdfDoc, png_path: &str) -> anyhow::Result<()> {
    println!("PDF pages = {}", doc.page_count());
    let (w, h, rgba) = doc.render_page(0, 2.0)?;
    assert!(w > 0 && h > 0, "渲染宽高必须 > 0");
    assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4, "RGBA 长度应为 w*h*4");

    let total = (w as usize) * (h as usize);
    let mut nonzero = 0usize;
    let mut inked = 0usize;
    for px in rgba.chunks_exact(4) {
        if px[0] != 0 || px[1] != 0 || px[2] != 0 {
            nonzero += 1;
        }
        if px[0] < 200 || px[1] < 200 || px[2] < 200 {
            inked += 1;
        }
    }
    let nonempty_ratio = nonzero as f64 / total as f64;
    let ink_ratio = inked as f64 / total as f64;
    println!("page0 rendered: {w}x{h}");
    println!("nonempty_ratio = {nonempty_ratio:.4}");
    println!("ink_ratio      = {ink_ratio:.6}  (低比例≈文字墨迹)");

    // 保存 PNG（用 image crate，RGBA8）。
    let img = image::RgbaImage::from_raw(w, h, rgba).expect("RGBA 尺寸应匹配");
    img.save(png_path)?;
    println!("saved PNG: {png_path}");

    // PDF 单页 612x792 @2x 的 RGBA 内存占用参考。
    let single = 612u64 * 2 * 792 * 2 * 4;
    println!(
        "单页 612x792 @2x RGBA = {} bytes ({:.2} MiB) —— 只渲当前页即为峰值纹理量级",
        single,
        single as f64 / 1024.0 / 1024.0
    );
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let arg = std::env::args().nth(1).map(PathBuf::from);
    let path: PathBuf = match arg {
        Some(p) => p,
        None => {
            let p = PathBuf::from("/tmp/pdf_probe_min.pdf");
            write_min_cjk_pdf(&p)?;
            println!("wrote minimal CJK PDF: {} ({} bytes)", p.display(), std::fs::metadata(&p)?.len());
            p
        }
    };
    let doc = PdfDoc::open(&path)?;
    print_and_save(&doc, "/tmp/pdf_page0.png")?;

    // 顺便抽取文本（中文能否抽出取决于字体编码；仅打印长度避免乱码噪音）。
    match doc.text_of_page(0) {
        Ok(t) => println!("text_of_page(0): {} chars", t.chars().count()),
        Err(e) => println!("text_of_page(0) 失败: {e}"),
    }
    Ok(())
}
