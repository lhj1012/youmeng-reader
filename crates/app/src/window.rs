//! 窗口大小持久化：关闭窗口时记住内尺寸，下次打开恢复。
//!
//! 数据存放在 `app_settings` KV（与其它应用设置同一个库）：
//! - `window.size.v1` = `[w, h]`（egui 逻辑点，即 winit 的 inner_size / pixels_per_point）。
//!
//! 流程：
//! 1. 启动前（`main.rs` 构造 `ViewportBuilder` 时）调用 [`load`]：有记录就
//!    `with_inner_size(记录)`，否则用默认 960×720；
//! 2. 每个 `update` 帧调用 [`WindowSizeTracker::observe`]：从 `ViewportInfo.inner_rect`
//!    读取当前内尺寸，只有“尺寸已稳定 300ms”才写回（拖动边缘过程中不写库、
//!    也不每帧写，避免频繁 fsync 卡顿）；
//! 3. 退出时（`on_exit` / 最后一次 update）若尺寸与上次保存不同再写一次。

use std::time::{Duration, Instant};

/// 默认窗口尺寸（逻辑点）——没有保存记录时使用。
pub const DEFAULT_SIZE: [f32; 2] = [960.0, 720.0];
/// 允许恢复的最小尺寸；更小的异常记录当作没有记录。
pub const MIN_SIZE: f32 = 320.0;
/// 允许恢复的最大边长（防御坏数据把窗口放到屏幕外）。
pub const MAX_SIZE: f32 = 10000.0;

/// app_settings KV 键。
pub const KEY_WINDOW_SIZE: &str = "window.size.v1";

/// 读到的窗口尺寸是否可用（不是 NaN、不是极小值）。
pub fn sanitize(size: [f32; 2]) -> Option<[f32; 2]> {
    let w = size[0];
    let h = size[1];
    if !w.is_finite() || !h.is_finite() {
        return None;
    }
    if w < MIN_SIZE || h < MIN_SIZE {
        return None;
    }
    Some([w.min(MAX_SIZE), h.min(MAX_SIZE)])
}

/// 启动时读取上次保存的窗口内尺寸；没有/损坏则返回默认值。
pub fn load(store: &youmeng_core::store::Store) -> [f32; 2] {
    match store.get_app_json::<[f32; 2]>(KEY_WINDOW_SIZE) {
        Ok(Some(v)) => sanitize(v).unwrap_or(DEFAULT_SIZE),
        _ => DEFAULT_SIZE,
    }
}

/// 每个 `update` 帧观察窗口大小；变化稳定后写回 KV。
pub struct WindowSizeTracker {
    /// 最近一次写入数据库的尺寸（用于去重）。
    saved: Option<[f32; 2]>,
    /// 正在等待稳定的新尺寸。
    candidate: Option<[f32; 2]>,
    /// `candidate` 开始出现的时刻。
    candidate_since: Instant,
    /// 上次看过（上一帧）的尺寸。
    last_seen: Option<[f32; 2]>,
}

impl WindowSizeTracker {
    pub fn new() -> Self {
        Self {
            saved: None,
            candidate: None,
            candidate_since: Instant::now(),
            last_seen: None,
        }
    }

    /// 用启动时读到的“当前已保存值”初始化去重状态。
    pub fn with_saved(saved: [f32; 2]) -> Self {
        let mut t = Self::new();
        t.saved = Some(saved);
        t
    }

    /// 每帧调用：`size` 为当前窗口内尺寸（逻辑点，取整到 1 点）。
    /// 返回 Some(size) 表示这一帧刚把新尺寸写入了数据库（调用方负责 set_app_json）。
    pub fn observe(&mut self, size: [f32; 2], now: Instant) -> Option<[f32; 2]> {
        let s = [size[0].round(), size[1].round()];
        if sanitize(s).is_none() {
            return None;
        }
        // 与上次已保存值相同 → 无事可做。
        if self.saved == Some(s) {
            self.candidate = None;
            return None;
        }
        // 尺寸还在变（拖动中）→ 只重置稳定计时，不写库。
        match self.candidate {
            Some(c) if c == s => {
                // 与上一帧相比没变；稳定计时继续。
            }
            _ => {
                self.candidate = Some(s);
                self.candidate_since = now;
            }
        }
        self.last_seen = Some(s);
        // 稳定满 400ms 才写（拖动过程中每一帧都会改尺寸，不应写库）。
        if now.saturating_duration_since(self.candidate_since) >= Duration::from_millis(400) {
            self.saved = Some(s);
            self.candidate = None;
            return Some(s);
        }
        None
    }

    /// 是否有等待稳定写入的候选尺寸（需要定时唤醒重绘以完成写回）。
    pub fn is_pending(&self) -> bool {
        self.candidate.is_some()
    }

    /// 退出前调用：若最后一帧看到的尺寸与已保存的不同（例如用户拖完立刻关窗口，
    /// 没等够 400ms 稳定时间），补写一次。
    pub fn flush(&mut self) -> Option<[f32; 2]> {
        if let Some(s) = self.last_seen {
            if self.saved != Some(s) && sanitize(s).is_some() {
                self.saved = Some(s);
                return Some(s);
            }
        }
        None
    }
}

impl Default for WindowSizeTracker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_rejects_bad_values() {
        assert_eq!(sanitize([960.0, 720.0]), Some([960.0, 720.0]));
        assert_eq!(sanitize([0.0, 0.0]), None);
        assert_eq!(sanitize([191.0, 720.0]), None);
        assert_eq!(sanitize([f32::NAN, 720.0]), None);
        assert_eq!(sanitize([20000.0, 720.0]), Some([10000.0, 720.0]));
    }

    #[test]
    fn observe_writes_only_after_size_stable() {
        let mut t = WindowSizeTracker::with_saved([960.0, 720.0]);
        let t0 = Instant::now();
        // 拖动中：连续变化 → 不写。
        assert_eq!(t.observe([900.0, 700.0], t0), None);
        assert_eq!(t.observe([800.0, 650.0], t0 + Duration::from_millis(100)), None);
        assert_eq!(t.observe([700.0, 600.0], t0 + Duration::from_millis(200)), None);
        // 停在 700×600 后 400ms → 写。
        assert_eq!(
            t.observe([700.0, 600.0], t0 + Duration::from_millis(650)),
            Some([700.0, 600.0])
        );
        // 此后相同尺寸不再写。
        assert_eq!(t.observe([700.0, 600.0], t0 + Duration::from_millis(2000)), None);
    }

    #[test]
    fn flush_persists_last_seen_size() {
        let mut t = WindowSizeTracker::with_saved([960.0, 720.0]);
        let t0 = Instant::now();
        assert_eq!(t.observe([640.0, 480.0], t0), None);
        // 立刻退出：没到 400ms，但 flush 补写。
        assert_eq!(t.flush(), Some([640.0, 480.0]));
        assert_eq!(t.flush(), None);
    }
}
