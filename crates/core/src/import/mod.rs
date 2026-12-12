//! 书籍导入子系统：TXT 全链路、章节扫描，以及（尽力完成）EPUB 导入。

pub mod epub;
pub mod pdf;
pub mod txt;
pub mod toc_scan;

pub use epub::{
    import_epub_bytes, import_epub_file, EpubChapter, EpubImageRef, EpubImport, EpubManifest,
    EpubStyleRun,
};
pub use pdf::{import_pdf_bytes, import_pdf_file, pdf_source_path, PdfImport};
pub use txt::{
    detect_and_decode, import_txt_bytes, import_txt_file, normalize_newlines, DetectedEncoding,
    ImportError, TxtImport, TxtManifest,
};
pub use toc_scan::scan_chapters;
// 注意：`toc_scan::TocEntry` 与 `crate::book::TocEntry`（持久化模型）不同，这里不重导出到 crate 根，
// 使用方以 `youmeng_core::import::toc_scan::TocEntry` 访问。
