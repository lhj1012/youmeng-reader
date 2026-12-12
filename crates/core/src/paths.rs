//! 跨平台数据目录解析。
//!
//! 解析顺序（优先级从高到低）：
//! 1. `dirs::data_dir()/YoumengReader`（Windows = `%APPDATA%\YoumengReader`，
//!    Linux = `$XDG_DATA_HOME/YoumengReader` 或 `$HOME/.local/share/YoumengReader`）
//! 2. `<exe 所在目录>/data`
//! 3. `<临时目录>/YoumengReader`
//!
//! 每个候选都尝试 `create_dir_all` 并做一次写探测；第一个可写的胜出。
//! 全部失败时返回最后一个候选（通常为 temp），由调用方降级到内存库，**绝不 panic**。
//! 这里不硬编码任何 Linux 专属路径，Windows 上 `HOME` 缺失也不会导致启动失败。

use std::path::{Path, PathBuf};

/// 应用数据子目录名。
const APP_DIR: &str = "YoumengReader";

/// 生成默认候选目录列表（按优先级排序）。
pub fn default_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(base) = dirs::data_dir() {
        v.push(base.join(APP_DIR));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            v.push(parent.join("data"));
        }
    }
    v.push(std::env::temp_dir().join(APP_DIR));
    v
}

/// 依次尝试候选目录，返回第一个“可创建且可写”的目录。
/// 全部失败时回退到最后一个候选（不 panic）。
pub fn resolve_from(candidates: &[PathBuf]) -> PathBuf {
    for dir in candidates {
        if dir_writable(dir) {
            return dir.clone();
        }
    }
    candidates
        .last()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join(APP_DIR))
}

/// 判断目录是否可创建且可写（写一个探针文件后删除）。
fn dir_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".youmeng_write_probe");
    match std::fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 解析并确保一个可写的数据根目录（应用启动时调用）。
pub fn resolve_data_root() -> PathBuf {
    resolve_from(&default_candidates())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "youmeng_paths_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
    }

    #[test]
    fn resolve_creates_writable_dir_under_temp() {
        let base = unique("create");
        let candidates = vec![base.clone()];
        let got = resolve_from(&candidates);
        assert_eq!(got, base);
        assert!(got.is_dir(), "应已创建目录");
        // 可写性验证：能再写一个文件。
        let f = got.join("probe2.txt");
        std::fs::write(&f, b"hi").expect("目录应可写");
        let _ = std::fs::remove_file(&f);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_falls_back_when_first_unwritable() {
        // 第一个候选：以一个普通文件作父级，create_dir_all 必失败。
        let file = unique("file");
        let _ = std::fs::write(&file, b"x");
        let bad = file.join("sub");
        let good = unique("good");
        let got = resolve_from(&[bad, good.clone()]);
        assert_eq!(got, good, "应回退到可写的第二个候选");
        assert!(got.is_dir());
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir_all(&good);
    }
}
