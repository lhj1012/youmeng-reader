//! 整书排版结果的磁盘缓存。
//!
//! 背景：380 万字的书整本整形约需 1 秒 CPU（epaint 逐字度量），窗口尺寸或排版参数
//! 一变就必须重排。用户「关书再开」或「重开阅读器」时，只要排版参数与窗口尺寸没变，
//! 就没有理由再算一遍——把上次的行元素与分页直接落盘复用，"打开书籍" 从 1 秒降到几十毫秒。
//!
//! 失效规则（宁可不用，也不能用错）：
//! - key = 书籍 id + 排版签名（宽/高/字号/行距/段距/缩进/四边边距/字距/对齐/字体）
//!   + 正文 UTF-16 长度 + 正文首尾指纹 + 排版算法版本；
//!   任何一项变化都会得到不同的文件名，旧文件自然不会再被读到（并被清理）。
//! - 文件自带魔数 + 版本 + 元素/页数；长度不符或解析失败一律当作无缓存。
//!
//! 缓存目录：`<data_root>/cache/layout/`，只保留最近 [`MAX_FILES`] 份。

use crate::ui::paging::PageElement;
use std::path::{Path, PathBuf};

/// 文件魔数（含内部格式版本：排版编码一旦改变就换掉，旧文件全部作废）。
const MAGIC: &[u8; 8] = b"YMLYOUT2";
/// 排版算法版本：改变行/页产出规则的改动要 +1，避免复用旧结果。
const LAYOUT_CODE_REV: u32 = 2;
/// 缓存目录里最多保留多少份排版结果。
pub const MAX_FILES: usize = 8;

/// 缓存根目录（由 app 提供，通常是 `<data_root>/cache`）。
pub fn cache_dir(root: &Path) -> PathBuf {
    root.join("layout")
}

/// FNV-1a 64 位：跨平台稳定、无依赖、够快（只用来做文件名，不需要密码学强度）。
fn fnv1a(seed: u64, bytes: &[u8]) -> u64 {
    let mut h = seed;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn fnv_u32(seed: u64, v: u32) -> u64 {
    fnv1a(seed, &v.to_le_bytes())
}

fn fnv_u64(seed: u64, v: u64) -> u64 {
    fnv1a(seed, &v.to_le_bytes())
}

/// 正文指纹：长度 + 头尾各 512 字节。正文被替换/截断都会变。
pub fn text_fingerprint(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let mut h = fnv_u64(0xcbf2_9ce4_8422_2325, bytes.len() as u64);
    let head = &bytes[..bytes.len().min(512)];
    h = fnv1a(h, head);
    let tail_start = bytes.len().saturating_sub(512);
    h = fnv1a(h, &bytes[tail_start..]);
    h
}

/// 排版缓存 key。
pub fn key(
    book_id: i64,
    flat_sig: &[u32; 13],
    page_sig: &[u32; 13],
    units: usize,
    text_fp: u64,
) -> u64 {
    let mut h = fnv_u32(0xcbf2_9ce4_8422_2325, LAYOUT_CODE_REV);
    h = fnv_u64(h, book_id as u64);
    for v in flat_sig.iter().chain(page_sig.iter()) {
        h = fnv_u32(h, *v);
    }
    h = fnv_u64(h, units as u64);
    fnv_u64(h, text_fp)
}

/// 单个元素的定长记录长度（`PageElement` 两种形态）。
fn element_len(e: &PageElement) -> usize {
    match e {
        PageElement::TextRow { .. } => 1 + 4 + 4 + 4 + 4 + 1,
        PageElement::ImageBlock { .. } => 1 + 4 + 4 + 4,
    }
}

fn encode(elements: &[PageElement], pages: &[(usize, usize)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        8 + 8 + 8 + elements.iter().map(element_len).sum::<usize>() + pages.len() * 8,
    );
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(elements.len() as u32).to_le_bytes());
    out.extend_from_slice(&(pages.len() as u32).to_le_bytes());
    for e in elements {
        match e {
            PageElement::TextRow {
                start,
                end,
                height,
                indent,
                heading,
            } => {
                out.push(0);
                out.extend_from_slice(&(*start as u32).to_le_bytes());
                out.extend_from_slice(&(*end as u32).to_le_bytes());
                out.extend_from_slice(&height.to_bits().to_le_bytes());
                out.extend_from_slice(&indent.to_bits().to_le_bytes());
                out.push(u8::from(*heading));
            }
            PageElement::ImageBlock {
                image_index,
                height,
                width,
            } => {
                out.push(1);
                out.extend_from_slice(&(*image_index as u32).to_le_bytes());
                out.extend_from_slice(&height.to_bits().to_le_bytes());
                out.extend_from_slice(&width.to_bits().to_le_bytes());
            }
        }
    }
    for (s, e) in pages {
        out.extend_from_slice(&(*s as u32).to_le_bytes());
        out.extend_from_slice(&(*e as u32).to_le_bytes());
    }
    out
}

fn decode(bytes: &[u8]) -> Option<(Vec<PageElement>, Vec<(usize, usize)>)> {
    if bytes.len() < 16 || &bytes[..8] != MAGIC {
        return None;
    }
    let n_elem = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    let n_page = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
    let mut pos = 16usize;
    let mut elements = Vec::with_capacity(n_elem);
    for _ in 0..n_elem {
        let tag = *bytes.get(pos)?;
        pos += 1;
        match tag {
            0 => {
                let start = u32::from_le_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?) as usize;
                let end = u32::from_le_bytes(bytes.get(pos + 4..pos + 8)?.try_into().ok()?) as usize;
                let hb = u32::from_le_bytes(bytes.get(pos + 8..pos + 12)?.try_into().ok()?);
                let ib = u32::from_le_bytes(bytes.get(pos + 12..pos + 16)?.try_into().ok()?);
                let heading = *bytes.get(pos + 16)? != 0;
                pos += 17;
                elements.push(PageElement::TextRow {
                    start,
                    end,
                    height: f32::from_bits(hb),
                    indent: f32::from_bits(ib),
                    heading,
                });
            }
            1 => {
                let index = u32::from_le_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?) as usize;
                let hb = u32::from_le_bytes(bytes.get(pos + 4..pos + 8)?.try_into().ok()?);
                let wb = u32::from_le_bytes(bytes.get(pos + 8..pos + 12)?.try_into().ok()?);
                pos += 12;
                elements.push(PageElement::ImageBlock {
                    image_index: index,
                    height: f32::from_bits(hb),
                    width: f32::from_bits(wb),
                });
            }
            _ => return None,
        }
    }
    let mut pages = Vec::with_capacity(n_page);
    for _ in 0..n_page {
        let s = u32::from_le_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?) as usize;
        let e = u32::from_le_bytes(bytes.get(pos + 4..pos + 8)?.try_into().ok()?) as usize;
        pos += 8;
        pages.push((s, e));
    }
    if pos != bytes.len() {
        return None;
    }
    Some((elements, pages))
}

/// 读一份缓存；不存在 / 损坏 / 版本不符都返回 `None`。
pub fn load_from(dir: &Path, key: u64) -> Option<(Vec<PageElement>, Vec<(usize, usize)>)> {
    let path = dir.join(format!("{key:016x}.bin"));
    let bytes = std::fs::read(path).ok()?;
    decode(&bytes)
}

/// 写一份缓存（先写临时文件再 rename，避免半截文件）。失败静默忽略。
pub fn store_to(dir: &Path, key: u64, elements: &[PageElement], pages: &[(usize, usize)]) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let bytes = encode(elements, pages);
    let path = dir.join(format!("{key:016x}.bin"));
    let tmp = dir.join(format!("{key:016x}.bin.tmp"));
    if std::fs::write(&tmp, &bytes).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return;
    }
    prune(dir);
}

/// 只保留最近 [`MAX_FILES`] 份（按修改时间），删掉更旧的。
pub fn prune(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "bin").unwrap_or(false))
        .filter_map(|e| {
            let t = e.metadata().ok()?.modified().ok()?;
            Some((t, e.path()))
        })
        .collect();
    if files.len() <= MAX_FILES {
        return;
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in files.into_iter().skip(MAX_FILES) {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "youmeng_layout_cache_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
    }

    fn sample() -> (Vec<PageElement>, Vec<(usize, usize)>) {
        (
            vec![
                PageElement::TextRow {
                    start: 0,
                    end: 20,
                    height: 28.875,
                    indent: 34.0,
                    heading: true,
                },
                PageElement::ImageBlock {
                    image_index: 3,
                    height: 120.5,
                    width: 200.25,
                },
                PageElement::TextRow {
                    start: 21,
                    end: 44,
                    height: 28.875,
                    indent: 0.0,
                    heading: false,
                },
            ],
            vec![(0, 20), (20, 44)],
        )
    }

    #[test]
    fn roundtrip_preserves_elements_and_pages() {
        let dir = tmp_dir("rt");
        let (elements, pages) = sample();
        let k = key(7, &[1u32; 13], &[2u32; 13], 44, 0xdead_beef);
        store_to(&dir, k, &elements, &pages);
        let (e2, p2) = load_from(&dir, k).expect("命中缓存");
        assert_eq!(e2.len(), elements.len());
        assert_eq!(p2, pages);
        for (a, b) in e2.iter().zip(elements.iter()) {
            match (a, b) {
                (
                    PageElement::TextRow {
                        start: s1,
                        end: e1,
                        height: h1,
                        indent: i1,
                        heading: hd1,
                    },
                    PageElement::TextRow {
                        start: s2,
                        end: e2,
                        height: h2,
                        indent: i2,
                        heading: hd2,
                    },
                ) => {
                    assert_eq!((s1, e1, hd1), (s2, e2, hd2));
                    assert!((h1 - h2).abs() < 1e-6 && (i1 - i2).abs() < 1e-6);
                }
                (
                    PageElement::ImageBlock {
                        image_index: i1,
                        height: h1,
                        width: w1,
                    },
                    PageElement::ImageBlock {
                        image_index: i2,
                        height: h2,
                        width: w2,
                    },
                ) => {
                    assert_eq!(i1, i2);
                    assert!((h1 - h2).abs() < 1e-6 && (w1 - w2).abs() < 1e-6);
                }
                _ => panic!("元素形态必须一致"),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn different_key_misses_and_corrupt_file_is_ignored() {
        let dir = tmp_dir("miss");
        let (elements, pages) = sample();
        let k1 = key(1, &[0u32; 13], &[0u32; 13], 44, 1);
        let k2 = key(1, &[0u32; 13], &[1u32; 13], 44, 1);
        store_to(&dir, k1, &elements, &pages);
        assert!(load_from(&dir, k1).is_some());
        assert!(load_from(&dir, k2).is_none(), "签名不同必须不命中");
        // 损坏文件：魔数/长度不符时当无缓存，不 panic。
        let bad = dir.join(format!("{k2:016x}.bin"));
        std::fs::write(&bad, b"not a cache file").unwrap();
        assert!(load_from(&dir, k2).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_keeps_only_most_recent_files() {
        let dir = tmp_dir("prune");
        let (elements, pages) = sample();
        for i in 0..(MAX_FILES + 4) {
            store_to(&dir, key(i as i64, &[0u32; 13], &[0u32; 13], 44, 0), &elements, &pages);
            // 保证修改时间有差异（部分文件系统的 mtime 精度为 1s）。
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let n = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).count();
        assert!(n <= MAX_FILES, "缓存目录应被裁剪到 {MAX_FILES} 份以内，实得 {n}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn text_fingerprint_changes_with_content() {
        let a = text_fingerprint("第一章 夜色像温润的墨玉");
        let b = text_fingerprint("第一章 夜色像温润的墨玉，");
        assert_ne!(a, b);
        assert_eq!(a, text_fingerprint("第一章 夜色像温润的墨玉"));
        assert_ne!(text_fingerprint("a"), text_fingerprint("b"));
    }
}
