//! PDF 渲染后端（MuPDF 0.8）——页光栅化为 RGBA，再上传 egui 纹理。
//!
//! 仅启用 `pdf` feature 时编译（见 `lib.rs` 的 `#[cfg(feature = "pdf")]`）。
//! TXT / EPUB 走文本重排自绘；PDF 走本模块「整页光栅化 → 整页纹理」显示。
//!
//! 使用到的 mupdf 0.8.0 真实 API：
//! - `mupdf::Document::open(&path)`
//! - `Document::page_count() -> Result<i32>`
//! - `Document::load_page(i32) -> Result<Page>`
//! - `Page::bounds() -> Result<Rect>`（点为单位，1pt = 1/72 inch）
//! - `Page::to_pixmap(&Matrix, &Colorspace, alpha, show_extras) -> Result<Pixmap>`
//! - `Page::text(TextExtractOptions::default()) -> Result<String>`
//! - `mupdf::Matrix::new_scale(sx, sy)` / `mupdf::Colorspace::device_rgb()`
//! - `Pixmap::{width, height, n, stride, samples}`

use std::path::Path;

use mupdf::{Colorspace, Document, Matrix, Page, TextExtractOptions};

/// 一页的原始点尺寸（未缩放，单位 pt）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width_pt: f32,
    pub height_pt: f32,
}

/// 一个打开的 PDF 文档（持有 MuPDF `Document`）。
pub struct PdfDoc {
    doc: Document,
    page_count: usize,
}

impl PdfDoc {
    /// 打开路径处的文档并读取页数。
    ///
    /// 注意：`mupdf::Document::open` 要求 `AsRef<FilePath>`；`FilePath` 在 **Windows 上是
    /// `str`**（仅接受 UTF-8 路径），`&Path` 只在 unix 实现 `AsRef<FilePath>`。为跨平台，
    /// 这里统一转成 `String`（UTF-8）再打开。
    pub fn open<P: AsRef<Path>>(path: P) -> anyhow::Result<Self> {
        let path_ref: &Path = path.as_ref();
        let path_str = path_ref.to_string_lossy().into_owned();
        let doc = Document::open(&path_str)
            .map_err(|e| anyhow::anyhow!("MuPDF 打开文档失败 {:?}: {e}", path_ref))?;
        let n = doc
            .page_count()
            .map_err(|e| anyhow::anyhow!("读取页数失败: {e}"))?;
        if n < 0 {
            anyhow::bail!("页数非法: {n}");
        }
        Ok(Self {
            doc,
            page_count: n as usize,
        })
    }

    /// 文档总页数。
    pub fn page_count(&self) -> usize {
        self.page_count
    }

    /// 第 `index` 页的原始点尺寸（供按面板宽度推导缩放比）。
    pub fn page_size(&self, index: usize) -> anyhow::Result<PageSize> {
        if index >= self.page_count {
            anyhow::bail!("页索引越界: {index} >= {}", self.page_count);
        }
        let page: Page = self
            .doc
            .load_page(index as i32)
            .map_err(|e| anyhow::anyhow!("load_page({index}) 失败: {e}"))?;
        let b = page
            .bounds()
            .map_err(|e| anyhow::anyhow!("bounds 失败: {e}"))?;
        Ok(PageSize {
            width_pt: (b.x1 - b.x0).max(1.0),
            height_pt: (b.y1 - b.y0).max(1.0),
        })
    }

    /// 渲染第 `index` 页为 RGBA8（行优先、straight alpha，白底不透明）。
    ///
    /// `scale` 是相对 PDF 72dpi 的缩放倍数（1.0≈72dpi，2.0≈144dpi）。
    /// 返回 `(width, height, rgba)`，其中 `rgba.len() == width*height*4`。
    pub fn render_page(&self, index: usize, scale: f32) -> anyhow::Result<(u32, u32, Vec<u8>)> {
        if index >= self.page_count {
            anyhow::bail!("页索引越界: {index} >= {}", self.page_count);
        }
        if !scale.is_finite() || scale <= 0.0 {
            anyhow::bail!("非法缩放比: {scale}");
        }
        let page: Page = self
            .doc
            .load_page(index as i32)
            .map_err(|e| anyhow::anyhow!("load_page({index}) 失败: {e}"))?;

        let cs = Colorspace::device_rgb();
        let matrix = Matrix::new_scale(scale, scale);
        // alpha=false => 不透明（白底），无需再合成；show_extras=true => 含标注。
        let pix = page
            .to_pixmap(&matrix, &cs, false, true)
            .map_err(|e| anyhow::anyhow!("to_pixmap 失败: {e}"))?;

        let w = pix.width();
        let h = pix.height();
        let n = pix.n() as usize; // 通常 3 (RGB)
        let stride = pix.stride().max(0) as usize;
        let samples = pix.samples();

        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        let row_bytes = w as usize * n;
        for y in 0..h as usize {
            let row = y * stride;
            // 逐行拷贝，避免把 stride 尾部 padding 当成像素。
            for x in 0..w as usize {
                let si = row + x * n;
                let di = (y * w as usize + x) * 4;
                if si + n <= samples.len() {
                    if n >= 3 {
                        rgba[di] = samples[si];
                        rgba[di + 1] = samples[si + 1];
                        rgba[di + 2] = samples[si + 2];
                        rgba[di + 3] = if n >= 4 { samples[si + 3] } else { 255 };
                    } else {
                        // 灰度兜底
                        let g = samples[si];
                        rgba[di] = g;
                        rgba[di + 1] = g;
                        rgba[di + 2] = g;
                        rgba[di + 3] = 255;
                    }
                } else {
                    rgba[di + 3] = 255;
                }
            }
            let _ = row_bytes;
        }
        Ok((w, h, rgba))
    }

    /// 抽取第 `index` 页文本（纯文本检索/复制用；PDF 搜索为 Todo）。
    pub fn text_of_page(&self, index: usize) -> anyhow::Result<String> {
        if index >= self.page_count {
            anyhow::bail!("页索引越界: {index} >= {}", self.page_count);
        }
        let page: Page = self
            .doc
            .load_page(index as i32)
            .map_err(|e| anyhow::anyhow!("load_page({index}) 失败: {e}"))?;
        page.text(TextExtractOptions::default())
            .map_err(|e| anyhow::anyhow!("抽取文本失败: {e}"))
    }
}

/// 把 RGBA8 字节转成 egui 的 `ColorImage`（straight alpha）。
pub fn color_image_from_rgba(width: u32, height: u32, rgba: &[u8]) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], rgba)
}

/// 渲染一页并直接上传成 egui 纹理（供阅读页整页显示）。返回 `(texture, w, h)`。
pub fn load_page_texture(
    ctx: &egui::Context,
    doc: &PdfDoc,
    index: usize,
    scale: f32,
    name: impl Into<String>,
) -> anyhow::Result<(egui::TextureHandle, u32, u32)> {
    let (w, h, rgba) = doc.render_page(index, scale)?;
    let img = color_image_from_rgba(w, h, &rgba);
    let tex = ctx.load_texture(name, img, egui::TextureOptions::LINEAR);
    Ok((tex, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// 最小合法单页 PDF（内置 Helvetica），写入临时文件。
    fn write_min_pdf(path: &Path) {
        let content = "BT /F1 24 Tf 72 700 Td (Hello PDF) Tj ET";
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
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        let mut offsets = Vec::new();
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
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(&out).unwrap();
    }

    #[test]
    fn opens_renders_and_extracts_text() {
        let path = std::env::temp_dir().join(format!(
            "youmeng_pdf_unit_{}.pdf",
            std::process::id()
        ));
        write_min_pdf(&path);
        let doc = PdfDoc::open(&path).unwrap();
        assert_eq!(doc.page_count(), 1);
        let size = doc.page_size(0).unwrap();
        assert!((size.width_pt - 612.0).abs() < 1.0, "宽应≈612pt");
        assert!((size.height_pt - 792.0).abs() < 1.0, "高应≈792pt");

        let (w, h, rgba) = doc.render_page(0, 2.0).unwrap();
        assert_eq!(w, 1224);
        assert_eq!(h, 1584);
        assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
        // 存在“墨迹”像素（任一通道 < 200），证明确有内容渲染。
        let ink = rgba
            .chunks_exact(4)
            .filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200)
            .count();
        assert!(ink > 0, "应渲染出文字像素");

        // 文本抽取应包含 "Hello"。
        let txt = doc.text_of_page(0).unwrap();
        assert!(txt.contains("Hello"), "应抽到文本: {txt:?}");
        let _ = std::fs::remove_file(&path);
    }
}
