//! 异步导入任务：工作线程只做「读文件 + 检测编码 + 解码 + 规范化 + 扫描章节 +（EPUB/PDF）落盘」，
//! **DB 入库回到 UI 线程**（rusqlite `Connection` 不跨线程）。
//!
//! 阶段报告限制说明：
//! - TXT 走 core 的 `detect_and_decode` + `normalize_newlines`，阶段是真实的（逐阶段上报）。
//! - EPUB / PDF 的 core 实现是 all-in-one（`import_epub_file` / `import_pdf_file`），
//!   无法在内部切分，只能在**外层**上报阶段（读文件 → 解码/解析 → 扫描 → 保存索引）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use youmeng_core::book::BookImage;

/// 导入阶段（顺序推进）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImportStage {
    ValidateFile,
    ReadFile,
    DetectEncoding,
    Decode,
    Normalize,
    ScanChapters,
    SaveIndex,
    Done,
}

impl ImportStage {
    /// 稳定顺序。
    pub const ALL: [ImportStage; 8] = [
        ImportStage::ValidateFile,
        ImportStage::ReadFile,
        ImportStage::DetectEncoding,
        ImportStage::Decode,
        ImportStage::Normalize,
        ImportStage::ScanChapters,
        ImportStage::SaveIndex,
        ImportStage::Done,
    ];

    /// 阶段中文名（进度面板显示）。
    pub fn label(self) -> &'static str {
        match self {
            ImportStage::ValidateFile => "校验文件",
            ImportStage::ReadFile => "读取文件",
            ImportStage::DetectEncoding => "检测编码",
            ImportStage::Decode => "解码",
            ImportStage::Normalize => "规范化",
            ImportStage::ScanChapters => "扫描卷章",
            ImportStage::SaveIndex => "保存索引",
            ImportStage::Done => "完成",
        }
    }

    /// 阶段序号（0 基）。
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// 阶段总数。
    pub fn total() -> usize {
        Self::ALL.len()
    }

    /// 该阶段对应的整体进度（0..=1）。
    pub fn fraction(self) -> f32 {
        self.index() as f32 / (Self::total().saturating_sub(1)) as f32
    }
}

/// 工作线程 → UI 线程的消息。
pub enum ImportMsg {
    /// 阶段推进。
    Stage(ImportStage),
    /// 工作线程已完成，交付待入库载荷。
    Finished(ImportPayload),
    /// 失败（中文错误）。
    Failed(String),
    /// 被用户取消。
    Cancelled,
}

/// 待入库载荷（DB 写入在 UI 线程完成）。
pub enum ImportPayload {
    Txt {
        title: String,
        source: Option<String>,
        text: String,
        encoding: String,
        char_len: usize,
        toc: Vec<(String, i64, i64)>,
    },
    Epub {
        title: String,
        author: Option<String>,
        source: Option<String>,
        text: String,
        char_len: usize,
        chapters: Vec<(String, i64, i64)>,
        images: Vec<BookImage>,
        images_stored: usize,
    },
    Pdf {
        title: String,
        source_path: String,
        byte_length: u64,
    },
}

/// 纯状态机：阶段只前进不后退（供 UI 进度面板与单测使用）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImportProgress {
    pub stage: ImportStage,
    pub fraction: f32,
}

impl Default for ImportProgress {
    fn default() -> Self {
        Self {
            stage: ImportStage::ValidateFile,
            fraction: 0.0,
        }
    }
}

impl ImportProgress {
    /// 应用一次阶段上报：单调前进。
    pub fn apply(&mut self, stage: ImportStage) {
        if stage > self.stage {
            self.stage = stage;
        }
        self.fraction = self.stage.fraction();
    }
}

/// 一次导入任务（空闲态可复用）。
pub struct ImportJob {
    rx: Receiver<ImportMsg>,
    /// 保留一个发送端，保证空闲态 `try_recv` 不会因断连而报错。
    _idle_tx: Sender<ImportMsg>,
    cancel: Arc<AtomicBool>,
    /// 当前阶段 / 进度。
    pub progress: ImportProgress,
    /// 是否正在导入（导入期间禁用导入按钮）。
    pub running: bool,
    /// 源文件名（进度面板显示）。
    pub source_name: String,
    /// 工作线程交付的待入库载荷。
    finished: Option<ImportPayload>,
    /// 失败信息。
    pub error: Option<String>,
    /// 是否被取消。
    pub cancelled: bool,
}

impl Default for ImportJob {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportJob {
    /// 空闲任务（无工作线程）。
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            rx,
            _idle_tx: tx,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: ImportProgress::default(),
            running: false,
            source_name: String::new(),
            finished: None,
            error: None,
            cancelled: false,
        }
    }

    /// 启动一次导入：文件选择已在 UI 线程完成，这里只 spawn 工作线程。
    pub fn start(&mut self, path: PathBuf, data_root: PathBuf) {
        let (tx, rx) = channel();
        self.rx = rx;
        self.cancel = Arc::new(AtomicBool::new(false));
        self.progress = ImportProgress::default();
        self.finished = None;
        self.error = None;
        self.cancelled = false;
        self.running = true;
        self.source_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("未命名")
            .to_string();

        let cancel = Arc::clone(&self.cancel);
        std::thread::spawn(move || {
            worker(&path, &data_root, &tx, &cancel);
        });
    }

    /// 请求取消。
    pub fn request_cancel(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// 拉取消息并推进状态机（每帧调用）。
    pub fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                ImportMsg::Stage(s) => self.progress.apply(s),
                ImportMsg::Finished(p) => {
                    self.progress.apply(ImportStage::Done);
                    self.finished = Some(p);
                    self.running = false;
                }
                ImportMsg::Failed(e) => {
                    self.error = Some(e);
                    self.running = false;
                }
                ImportMsg::Cancelled => {
                    self.cancelled = true;
                    self.running = false;
                }
            }
        }
    }

    /// 取走已完成载荷（只交付一次）。
    pub fn take_finished(&mut self) -> Option<ImportPayload> {
        self.finished.take()
    }
}

fn cancelled(cancel: &Arc<AtomicBool>) -> bool {
    cancel.load(Ordering::SeqCst)
}

/// 工作线程主体。
fn worker(path: &Path, data_root: &Path, tx: &Sender<ImportMsg>, cancel: &Arc<AtomicBool>) {
    let stage = |s: ImportStage| {
        let _ = tx.send(ImportMsg::Stage(s));
    };
    macro_rules! bail_if_cancelled {
        () => {
            if cancelled(cancel) {
                let _ = tx.send(ImportMsg::Cancelled);
                return;
            }
        };
    }

    stage(ImportStage::ValidateFile);
    bail_if_cancelled!();

    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !path.is_file() {
        let _ = tx.send(ImportMsg::Failed(format!("文件不存在：{}", path.display())));
        return;
    }
    if !matches!(ext.as_str(), "txt" | "epub" | "pdf") {
        crate::diag::log_line(&format!(
            "import rejected: unknown extension {:?} for {}",
            ext,
            path.display()
        ));
        let _ = tx.send(ImportMsg::Failed(format!(
            "无法识别的书籍格式「{}」，仅支持 TXT / EPUB / PDF",
            if ext.is_empty() { "无扩展名" } else { &ext }
        )));
        return;
    }

    match ext.as_str() {
        "txt" => {
            stage(ImportStage::ReadFile);
            bail_if_cancelled!();
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.send(ImportMsg::Failed(format!("读取失败: {e}")));
                    return;
                }
            };
            stage(ImportStage::DetectEncoding);
            bail_if_cancelled!();
            // core 的 detect_and_decode 一次完成「检测 + 解码」，此处外层分段上报。
            let (enc, raw) = youmeng_core::import::detect_and_decode(&bytes);
            if enc == youmeng_core::import::DetectedEncoding::Unknown {
                let _ = tx.send(ImportMsg::Failed(
                    "导入失败：无法识别文本编码（既非 BOM/严格 UTF-8，也不满足 GB18030 判据）"
                        .to_string(),
                ));
                return;
            }
            stage(ImportStage::Decode);
            bail_if_cancelled!();
            stage(ImportStage::Normalize);
            bail_if_cancelled!();
            let text = youmeng_core::import::normalize_newlines(&raw);
            drop(raw);
            drop(bytes);
            stage(ImportStage::ScanChapters);
            bail_if_cancelled!();
            let toc: Vec<(String, i64, i64)> = youmeng_core::import::scan_chapters(&text)
                .iter()
                .map(|e| (e.title.clone(), e.level, e.start_char_offset as i64))
                .collect();
            stage(ImportStage::SaveIndex);
            bail_if_cancelled!();
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("未命名")
                .to_string();
            let char_len = text.encode_utf16().count();
            let _ = tx.send(ImportMsg::Finished(ImportPayload::Txt {
                title,
                source: path.to_str().map(|s| s.to_string()),
                text,
                encoding: enc.as_str().to_string(),
                char_len,
                toc,
            }));
        }
        "epub" => {
            stage(ImportStage::ReadFile);
            bail_if_cancelled!();
            // core EPUB 导入是 all-in-one：解析 + 解码 + 落盘图片一起完成，只能外层报阶段。
            stage(ImportStage::Decode);
            let imp = match youmeng_core::import::import_epub_file(path, data_root) {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(ImportMsg::Failed(format!("EPUB 导入失败: {e}")));
                    return;
                }
            };
            bail_if_cancelled!();
            stage(ImportStage::Normalize);
            stage(ImportStage::ScanChapters);
            let chapters: Vec<(String, i64, i64)> = imp
                .chapters
                .iter()
                .map(|c| (c.title.clone(), c.level, c.start_char_offset as i64))
                .collect();
            stage(ImportStage::SaveIndex);
            bail_if_cancelled!();
            let images: Vec<BookImage> = imp
                .images
                .iter()
                .map(|i| BookImage {
                    text_offset: i.text_offset,
                    storage_path: i.storage_path.clone(),
                    alt: i.src.clone(),
                })
                .collect();
            let images_stored = images.iter().filter(|i| i.storage_path.is_some()).count();
            let _ = tx.send(ImportMsg::Finished(ImportPayload::Epub {
                title: imp.title,
                author: imp.author,
                source: path.to_str().map(|s| s.to_string()),
                text: imp.normalized_text,
                char_len: imp.normalized_character_length,
                chapters,
                images,
                images_stored,
            }));
        }
        "pdf" => {
            stage(ImportStage::ReadFile);
            bail_if_cancelled!();
            // core PDF 导入是 all-in-one（复制落盘 + 读元数据），只能外层报阶段。
            stage(ImportStage::Decode);
            let imp = match youmeng_core::import::import_pdf_file(path, data_root) {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(ImportMsg::Failed(format!("PDF 导入失败: {e}")));
                    return;
                }
            };
            bail_if_cancelled!();
            stage(ImportStage::Normalize);
            stage(ImportStage::ScanChapters);
            stage(ImportStage::SaveIndex);
            let _ = tx.send(ImportMsg::Finished(ImportPayload::Pdf {
                title: imp.title,
                source_path: imp.source_path,
                byte_length: imp.byte_length,
            }));
        }
        _ => unreachable!("扩展名已在上方校验"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 导入状态机阶段推进：经 channel 收到的阶段上报必须单调前进并映射到进度。
    #[test]
    fn import_stage_machine_advances_monotonically() {
        let (tx, rx) = channel::<ImportMsg>();
        for s in [
            ImportStage::ValidateFile,
            ImportStage::ReadFile,
            ImportStage::DetectEncoding,
            ImportStage::Decode,
            ImportStage::Normalize,
            ImportStage::ScanChapters,
            ImportStage::SaveIndex,
            ImportStage::Done,
        ] {
            tx.send(ImportMsg::Stage(s)).unwrap();
        }
        // 乱序 / 重复上报不应让阶段回退。
        tx.send(ImportMsg::Stage(ImportStage::ReadFile)).unwrap();

        let mut prog = ImportProgress::default();
        while let Ok(msg) = rx.try_recv() {
            if let ImportMsg::Stage(s) = msg {
                let before = prog.stage;
                prog.apply(s);
                // 乱序 / 重复上报：apply 必须吞掉回退，阶段只前进不后退。
                assert!(prog.stage >= before, "阶段回退：{:?} < {:?}", prog.stage, before);
            }
        }
        assert_eq!(prog.stage, ImportStage::Done);
        assert!((prog.fraction - 1.0).abs() < f32::EPSILON);
        assert_eq!(prog.stage.label(), "完成");
        assert_eq!(ImportStage::total(), 8);
    }

    /// 阶段序号 / 进度单调递增。
    #[test]
    fn stage_fraction_is_monotonic() {
        let mut prev = -1.0f32;
        for s in ImportStage::ALL {
            let f = s.fraction();
            assert!(f > prev, "{s:?} 进度未递增");
            assert!((0.0..=1.0).contains(&f));
            prev = f;
        }
    }
}
