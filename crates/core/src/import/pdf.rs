//! PDF 导入：**只复制源文件**到 `books/pdf/<contentHash>/source.pdf`，记录格式与页数占位。
//!
//! PDF 不做文本规范化（不进入 `content_documents`）；阅读页由 app 层的 MuPDF 后端
//! 按页光栅化显示。页数在**打开时惰性读取**（core 不依赖 mupdf，保持纯逻辑层可无依赖编译）。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::txt::{ImportError, Result};

/// PDF 导入产物。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfImport {
    /// 源文件字节的 SHA-256（用作落盘目录名）。
    pub content_hash: String,
    /// 书名（默认取文件名去扩展名）。
    pub title: String,
    /// 落盘目录 `books/pdf/<hash>/`。
    pub output_dir: String,
    /// 复制落盘后的源 PDF 绝对路径（阅读器打开用）。
    pub source_path: String,
    /// 源文件字节数。
    pub byte_length: u64,
    /// 页数（惰性，导入阶段为 `None`，打开时由 MuPDF 读取）。
    pub page_count: Option<usize>,
    pub created_at_unix: u64,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 校验 PDF 魔数（宽松：允许前 1 KiB 内出现 `%PDF-`）。
fn looks_like_pdf(bytes: &[u8]) -> bool {
    let probe = &bytes[..bytes.len().min(1024)];
    probe.windows(5).any(|w| w == b"%PDF-")
}

fn title_from_name(file_name: &str) -> String {
    let name = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = name
        .strip_suffix(".pdf")
        .or_else(|| name.strip_suffix(".PDF"))
        .unwrap_or(name);
    let stem = stem.trim();
    if stem.is_empty() {
        "未命名 PDF".to_string()
    } else {
        stem.to_string()
    }
}

/// 从字节导入 PDF：复制到 `books/pdf/<hash>/source.pdf` 并写 `manifest.json`。
pub fn import_pdf_bytes(
    bytes: &[u8],
    original_file_name: &str,
    data_root: &Path,
) -> Result<PdfImport> {
    if bytes.is_empty() {
        return Err(ImportError::Pdf("PDF 文件为空".to_string()));
    }
    if !looks_like_pdf(bytes) {
        return Err(ImportError::Pdf(
            "文件头未找到 PDF 魔数（%PDF-），可能不是合法 PDF".to_string(),
        ));
    }

    let content_hash = crate::store::sha256_hex(bytes);
    let output_dir = data_root.join("books").join("pdf").join(&content_hash);
    std::fs::create_dir_all(&output_dir)?;
    let source_path = output_dir.join("source.pdf");
    std::fs::write(&source_path, bytes)?;

    let title = title_from_name(original_file_name);
    let manifest = PdfImport {
        content_hash: content_hash.clone(),
        title: title.clone(),
        output_dir: output_dir.to_string_lossy().into_owned(),
        source_path: source_path.to_string_lossy().into_owned(),
        byte_length: bytes.len() as u64,
        page_count: None,
        created_at_unix: now_unix(),
    };
    std::fs::write(
        output_dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?.as_bytes(),
    )?;
    Ok(manifest)
}

/// 从磁盘文件导入 PDF。
pub fn import_pdf_file(source: &Path, data_root: &Path) -> Result<PdfImport> {
    let bytes = std::fs::read(source)?;
    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unnamed.pdf");
    import_pdf_bytes(&bytes, name, data_root)
}

/// 计算 `books/pdf/<hash>/source.pdf` 的规范路径（供测试/校验复用）。
pub fn pdf_source_path(data_root: &Path, content_hash: &str) -> PathBuf {
    data_root
        .join("books")
        .join("pdf")
        .join(content_hash)
        .join("source.pdf")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一个最小、合法的单页 PDF（latin，内置 Helvetica）。
    fn minimal_pdf() -> Vec<u8> {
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
        out
    }

    fn unique_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "youmeng_pdf_import_{tag}_{}_{}",
            std::process::id(),
            now_unix()
        ))
    }

    #[test]
    fn imports_pdf_copies_source_and_records_hash() {
        let bytes = minimal_pdf();
        let dir = unique_dir("ok");
        let _ = std::fs::remove_dir_all(&dir);
        let imp = import_pdf_bytes(&bytes, "我的文档.pdf", &dir).unwrap();
        assert_eq!(imp.title, "我的文档");
        assert_eq!(imp.content_hash, crate::store::sha256_hex(&bytes));
        assert_eq!(imp.byte_length, bytes.len() as u64);
        assert_eq!(imp.page_count, None);
        let copied = std::path::Path::new(&imp.source_path);
        assert!(copied.exists(), "应复制出 source.pdf");
        assert_eq!(std::fs::read(copied).unwrap(), bytes);
        // 目录里应有 manifest.json。
        assert!(std::path::Path::new(&imp.output_dir).join("manifest.json").exists());
        // 复制的规范路径一致。
        assert_eq!(copied, pdf_source_path(&dir, &imp.content_hash));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_non_pdf_bytes() {
        let dir = unique_dir("bad");
        let _ = std::fs::remove_dir_all(&dir);
        let err = import_pdf_bytes(b"not a pdf at all", "x.pdf", &dir).unwrap_err();
        assert!(matches!(err, ImportError::Pdf(_)), "非 PDF 应报 Pdf 错误");
        let err = import_pdf_bytes(b"", "x.pdf", &dir).unwrap_err();
        assert!(matches!(err, ImportError::Pdf(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
