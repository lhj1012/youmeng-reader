//! TXT 导入全链路：编码检测 → 解码 → 规范化 → 落盘（`normalized.txt` + `manifest.json`）。
//!
//! ## 编码检测策略
//!
//! 1. **BOM**：`EF BB BF`→UTF-8、`FF FE`→UTF-16LE、`FE FF`→UTF-16BE（剥离 BOM 后解码）。
//! 2. **严格 UTF-8**：对全量字节做 [`std::str::from_utf8`]，成功即判定为 UTF-8。
//! 3. **GB18030 候选**：采样前 64 KiB，用 `encoding_rs::GB18030` 解码，要求
//!    “非替换符比例 ≥ 0.98” 且 “双字节配对比率 ≥ 0.85”，否则视为无法识别。
//! 4. 其余 → [`DetectedEncoding::Unknown`]，**绝不静默回退系统默认编码**。
//!
//! ## 规范化
//!
//! 仅做三件事：去除开头的 BOM(U+FEFF)、`CRLF → LF`、`CR → LF`。
//! **不删除任何其它字符或空白**（包括行尾空格、连续空行、制表符）。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 检测出的源文件编码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Gb18030,
    /// 无法可靠识别：导入应失败，而不是猜测。
    Unknown,
}

impl DetectedEncoding {
    /// 稳定的字符串标识（写入 manifest）。
    pub fn as_str(self) -> &'static str {
        match self {
            DetectedEncoding::Utf8 => "utf-8",
            DetectedEncoding::Utf16Le => "utf-16le",
            DetectedEncoding::Utf16Be => "utf-16be",
            DetectedEncoding::Gb18030 => "gb18030",
            DetectedEncoding::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for DetectedEncoding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 导入错误。
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("无法识别文本编码（既非 BOM/严格 UTF-8，也不满足 GB18030 判据）")]
    UnknownEncoding,
    #[error("解码失败：{0}")]
    Decode(String),
    #[error("epub error: {0}")]
    Epub(String),
    #[error("pdf error: {0}")]
    Pdf(String),
}

pub type Result<T> = std::result::Result<T, ImportError>;

/// 采样窗口：64 KiB。
const SAMPLE_LIMIT: usize = 64 * 1024;
/// GB18030 候选：非替换符比例阈值。
const MIN_NON_REPLACEMENT_RATIO: f64 = 0.98;
/// GB18030 候选：双字节配对比率阈值。
const MIN_DOUBLE_BYTE_PAIR_RATIO: f64 = 0.85;

/// 计算 SHA-256 十六进制摘要。
fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 解码 UTF-16 字节流（已剥离 BOM），无效码元按 U+FFFD 处理。
fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i + 1 < bytes.len() {
        let lo = bytes[i];
        let hi = bytes[i + 1];
        let u = if little_endian {
            u16::from_le_bytes([lo, hi])
        } else {
            u16::from_be_bytes([lo, hi])
        };
        units.push(u);
        i += 2;
    }
    // 末尾奇数字节丢弃（不属于任何完整码元）。
    char::decode_utf16(units)
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// **采样** GB18030 判据统计：返回 (非替换符比例, 双字节配对比率)。
///
/// 配对比率 = 合法的双字节序列数 / 以高位引导字节（0x81..=0xFE）开始的多字节引导数。
/// 四字节 GB18030 序列（引导 0x81..=0xFE + 0x30..=0x39）也计为合法，但不计作“双字节配对”。
fn gb18030_plausibility(sample: &[u8]) -> (f64, f64) {
    let (decoded, _had_errors) = encoding_rs::GB18030.decode_without_bom_handling(sample);
    let total_chars = decoded.chars().count();
    let repl = decoded.chars().filter(|&c| c == '\u{FFFD}').count();
    let non_replacement_ratio = if total_chars == 0 {
        1.0
    } else {
        1.0 - repl as f64 / total_chars as f64
    };

    let mut lead_count = 0usize;
    let mut double_byte_pairs = 0usize;
    let mut i = 0usize;
    while i < sample.len() {
        let b = sample[i];
        if b < 0x80 {
            i += 1;
            continue;
        }
        if (0x81..=0xFE).contains(&b) {
            lead_count += 1;
            if i + 1 < sample.len() {
                let t = sample[i + 1];
                if (0x30..=0x39).contains(&t) {
                    // 四字节序列：0x81-0xFE + 0x30-0x39 + 0x81-0xFE + 0x30-0x39
                    if i + 3 < sample.len()
                        && (0x81..=0xFE).contains(&sample[i + 2])
                        && (0x30..=0x39).contains(&sample[i + 3])
                    {
                        i += 4;
                    } else {
                        i += 1;
                    }
                } else if (0x40..=0xFE).contains(&t) && t != 0x7F {
                    double_byte_pairs += 1;
                    i += 2;
                } else {
                    i += 1;
                }
            } else {
                i += 1;
            }
        } else {
            // 0x80 等非法引导字节
            i += 1;
        }
    }
    let pair_ratio = if lead_count == 0 {
        1.0
    } else {
        double_byte_pairs as f64 / lead_count as f64
    };
    (non_replacement_ratio, pair_ratio)
}

/// 检测编码并解码为原始字符串（尚未做换行规范化）。
///
/// 返回 [`DetectedEncoding::Unknown`] 表示无法可靠识别。
pub fn detect_and_decode(bytes: &[u8]) -> (DetectedEncoding, String) {
    // 1) BOM 分支
    if bytes.len() >= 3 && &bytes[0..3] == b"\xEF\xBB\xBF" {
        let rest = &bytes[3..];
        // BOM 声明的 UTF-8 仍要能严格解出。
        if let Ok(s) = std::str::from_utf8(rest) {
            return (DetectedEncoding::Utf8, s.to_string());
        }
        return (DetectedEncoding::Unknown, String::new());
    }
    if bytes.len() >= 2 && &bytes[0..2] == b"\xFF\xFE" {
        return (DetectedEncoding::Utf16Le, decode_utf16(&bytes[2..], true));
    }
    if bytes.len() >= 2 && &bytes[0..2] == b"\xFE\xFF" {
        return (DetectedEncoding::Utf16Be, decode_utf16(&bytes[2..], false));
    }

    // 2) 严格 UTF-8（全量）
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (DetectedEncoding::Utf8, s.to_string());
    }

    // 3) GB18030 候选（采样前 64 KiB）
    if !bytes.is_empty() {
        let mut n = bytes.len().min(SAMPLE_LIMIT);
        // 采样截断到接近边界时，多字节字符可能被切断，回退几个字节避免误判。
        if n < bytes.len() {
            n = n.saturating_sub(4);
        }
        let sample = &bytes[..n];
        let (non_repl, pair_ratio) = gb18030_plausibility(sample);
        if non_repl >= MIN_NON_REPLACEMENT_RATIO && pair_ratio >= MIN_DOUBLE_BYTE_PAIR_RATIO {
            let (decoded, _had_errors) = encoding_rs::GB18030.decode_without_bom_handling(bytes);
            return (DetectedEncoding::Gb18030, decoded.into_owned());
        }
    }

    (DetectedEncoding::Unknown, String::new())
}

/// 规范化：去开头 BOM(U+FEFF)、`CRLF→LF`、`CR→LF`，其余字符原样保留。
pub fn normalize_newlines(input: &str) -> String {
    let s = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\n' => out.push('\n'),
            other => out.push(other),
        }
    }
    out
}

/// `manifest.json` 的内容。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TxtManifest {
    /// 源字节的 SHA-256。
    pub content_hash: String,
    /// 规范化后字节（UTF-8）的 SHA-256。
    pub normalized_hash: String,
    /// 规范化后的 UTF-16 码元数。
    pub normalized_character_length: usize,
    /// 检测编码（字符串标识）。
    pub detected_encoding: String,
    /// 原始文件名。
    pub original_file_name: String,
    /// 原始字节数。
    pub original_byte_length: usize,
    /// 规范化后 UTF-8 字节数。
    pub normalized_byte_length: usize,
    /// 导入时间（Unix 秒）。
    pub created_at_unix: u64,
}

/// 一次 TXT 导入的结果。
#[derive(Debug, Clone)]
pub struct TxtImport {
    pub content_hash: String,
    pub normalized_hash: String,
    pub normalized_character_length: usize,
    pub detected_encoding: DetectedEncoding,
    pub original_file_name: String,
    /// 规范化后的全文（UTF-8、LF）。
    pub normalized_text: String,
    /// 落盘目录 `<data>/books/local_txt/<contentHash>/`。
    pub output_dir: PathBuf,
    pub manifest: TxtManifest,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 从字节导入一份 TXT：检测 → 解码 → 规范化 → 落盘。
///
/// `data_root` 为数据根目录（例如 `~/.local/share/youmeng-reader`），产物写入
/// `<data_root>/books/local_txt/<contentHash>/`。
pub fn import_txt_bytes(
    bytes: &[u8],
    original_file_name: &str,
    data_root: &Path,
) -> Result<TxtImport> {
    let (encoding, raw) = detect_and_decode(bytes);
    if encoding == DetectedEncoding::Unknown {
        return Err(ImportError::UnknownEncoding);
    }
    let normalized = normalize_newlines(&raw);

    let content_hash = sha256_hex(bytes);
    let normalized_hash = sha256_hex(normalized.as_bytes());
    let normalized_character_length = normalized.encode_utf16().count();

    let output_dir = data_root
        .join("books")
        .join("local_txt")
        .join(&content_hash);
    std::fs::create_dir_all(&output_dir)?;

    // 写 normalized.txt（UTF-8 无 BOM）。
    std::fs::write(output_dir.join("normalized.txt"), normalized.as_bytes())?;

    let manifest = TxtManifest {
        content_hash: content_hash.clone(),
        normalized_hash: normalized_hash.clone(),
        normalized_character_length,
        detected_encoding: encoding.as_str().to_string(),
        original_file_name: original_file_name.to_string(),
        original_byte_length: bytes.len(),
        normalized_byte_length: normalized.len(),
        created_at_unix: now_unix(),
    };
    let manifest_json = serde_json::to_string_pretty(&manifest)?;
    std::fs::write(output_dir.join("manifest.json"), manifest_json.as_bytes())?;

    Ok(TxtImport {
        content_hash,
        normalized_hash,
        normalized_character_length,
        detected_encoding: encoding,
        original_file_name: original_file_name.to_string(),
        normalized_text: normalized,
        output_dir,
        manifest,
    })
}

/// 从磁盘文件导入 TXT。
pub fn import_txt_file(source: &Path, data_root: &Path) -> Result<TxtImport> {
    let bytes = std::fs::read(source)?;
    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unnamed.txt");
    import_txt_bytes(&bytes, name, data_root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16_len(s: &str) -> usize {
        s.encode_utf16().count()
    }

    #[test]
    fn detects_bom_utf8_and_strips_bom() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("你好，世界！".as_bytes());
        let (enc, raw) = detect_and_decode(&bytes);
        assert_eq!(enc, DetectedEncoding::Utf8);
        let norm = normalize_newlines(&raw);
        assert_eq!(norm, "你好，世界！");
        assert!(!norm.starts_with('\u{FEFF}'));
        assert_eq!(utf16_len(&norm), 6);
    }

    #[test]
    fn detects_utf16le_bom() {
        let text = "中文UTF16测试";
        let mut bytes = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let (enc, raw) = detect_and_decode(&bytes);
        assert_eq!(enc, DetectedEncoding::Utf16Le);
        assert_eq!(normalize_newlines(&raw), text);
    }

    #[test]
    fn detects_utf16be_bom() {
        let text = "中文UTF16BE";
        let mut bytes = vec![0xFE, 0xFF];
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
        let (enc, raw) = detect_and_decode(&bytes);
        assert_eq!(enc, DetectedEncoding::Utf16Be);
        assert_eq!(normalize_newlines(&raw), text);
    }

    #[test]
    fn utf8_chinese_detected_and_length_checked() {
        let text = "第一章 初见\n\n夜色像一块温润的墨玉。\nCRLF 测试\r\n结束。";
        let bytes = text.as_bytes();
        let (enc, raw) = detect_and_decode(bytes);
        assert_eq!(enc, DetectedEncoding::Utf8);
        let norm = normalize_newlines(&raw);
        // CRLF / CR 都规范化成 LF，且不删除其它字符。
        assert_eq!(norm, "第一章 初见\n\n夜色像一块温润的墨玉。\nCRLF 测试\n结束。");
        assert_eq!(utf16_len(&norm), norm.encode_utf16().count());
    }

    #[test]
    fn gb18030_chinese_detected_and_decoded() {
        // 用 encoding_rs 生成一份 GB18030 字节。
        let text = "第三章 风起\n少年负剑独行，山高水远，江湖路长。\n他回头望了一眼故乡。";
        let (encoded, _enc, had_errors) = encoding_rs::GB18030.encode(text);
        assert!(!had_errors, "样本应能无损编码为 GB18030");
        let bytes = encoded.as_ref();

        let (enc, raw) = detect_and_decode(bytes);
        assert_eq!(enc, DetectedEncoding::Gb18030, "应识别为 GB18030");
        assert_eq!(raw, text, "解码结果应与原文一致");
        assert_eq!(utf16_len(&raw), utf16_len(text));
    }

    #[test]
    fn unknown_random_binary_is_rejected() {
        // 0x81 是高字节引导，但 0x7F 不是合法尾字节：既非合法 UTF-8，
        // GB18030 也应产生大量替换符、双字节配对比率为 0 → 判为 Unknown。
        let bytes = vec![0x81u8, 0x7F, 0x81, 0x7F, 0x81, 0x7F];
        let (enc, _raw) = detect_and_decode(&bytes);
        assert_eq!(enc, DetectedEncoding::Unknown);
    }

    #[test]
    fn normalize_preserves_spaces_and_blank_lines() {
        let input = "  a  \r\n\r\n\tb\t\r\n";
        let out = normalize_newlines(input);
        assert_eq!(out, "  a  \n\n\tb\t\n");
    }

    #[test]
    fn import_writes_normalized_and_manifest() {
        let dir = std::env::temp_dir().join(format!("youmeng_import_test_{}", now_unix()));
        let _ = std::fs::remove_dir_all(&dir);
        let text = "第一章 开始\r\n正文内容。\r\n";
        let imp = import_txt_bytes(text.as_bytes(), "sample.txt", &dir).unwrap();
        assert_eq!(imp.detected_encoding, DetectedEncoding::Utf8);
        assert_eq!(imp.normalized_text, "第一章 开始\n正文内容。\n");
        let out_dir = dir.join("books/local_txt").join(&imp.content_hash);
        assert!(out_dir.join("normalized.txt").exists());
        assert!(out_dir.join("manifest.json").exists());

        let norm = std::fs::read(out_dir.join("normalized.txt")).unwrap();
        assert_eq!(norm, imp.normalized_text.as_bytes());
        assert_eq!(sha256_hex(&norm), imp.normalized_hash);

        let manifest: TxtManifest =
            serde_json::from_slice(&std::fs::read(out_dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest.normalized_character_length, utf16_len(&imp.normalized_text));
        assert_eq!(manifest.detected_encoding, "utf-8");
        assert_eq!(manifest.original_file_name, "sample.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
