//! 自动阅读状态机：定时翻页 / 连续滚动两种驱动方式，暂停 / 继续 / 停止。
//! 纯计时逻辑，不依赖绘制；由阅读页每帧调用 `tick_*` 取得是否翻页 / 滚动增量。

use std::time::{Duration, Instant};

use youmeng_core::prefs_ext::AutoReadPreferences;

pub struct AutoRead {
    pub active: bool,
    /// 暂停：仍处于自动阅读会话（控制条保留），但不推进。
    pub paused: bool,
    last_tick: Instant,
    last_page_advance: Instant,
    /// 暂停指示条的最近显示时刻；暂停 3 秒后自动隐藏。
    overlay_poked_at: Instant,
}

pub const PAUSE_OVERLAY_HIDE_AFTER: Duration = Duration::from_secs(3);

impl Default for AutoRead {
    fn default() -> Self {
        Self {
            active: false,
            paused: false,
            last_tick: Instant::now(),
            last_page_advance: Instant::now(),
            overlay_poked_at: Instant::now(),
        }
    }
}

impl AutoRead {
    pub fn new() -> Self {
        Self::default()
    }

    /// 对齐 xaocen `_toggleAutoRead` 的切换语义：
    /// 空闲 → 开始；运行中 → 暂停（保留会话）；已暂停 → 继续；停止由控制条/设置里的「停止」负责。
    pub fn toggle(&mut self) {
        if !self.active {
            self.active = true;
            self.paused = false;
            self.reset();
        } else if self.paused {
            self.resume();
        } else {
            self.pause();
        }
    }

    /// 暂停（保留会话，控制条继续显示）。
    pub fn pause(&mut self) {
        if self.active {
            self.paused = true;
            self.overlay_poked_at = Instant::now();
        }
    }

    /// 继续。
    pub fn resume(&mut self) {
        if self.active {
            self.paused = false;
            self.reset();
        }
    }

    /// 停止：退出自动阅读会话。
    pub fn stop(&mut self) {
        self.active = false;
        self.paused = false;
        self.reset();
    }

    /// 是否真正在推进（未暂停）。
    pub fn running(&self) -> bool {
        self.active && !self.paused
    }

    /// 自动阅读控制条：运行中跟随阅读 chrome 一起自动隐藏；暂停 3 秒后隐藏。
    pub fn overlay_visible(&self, chrome_visible: bool) -> bool {
        if !self.active {
            return false;
        }
        if self.running() {
            chrome_visible
        } else {
            self.overlay_poked_at.elapsed() < PAUSE_OVERLAY_HIDE_AFTER
        }
    }

    /// 用户点正文/按钮时重新显示暂停指示条，并重新计算 3 秒隐藏时间。
    pub fn poke_overlay(&mut self) {
        self.overlay_poked_at = Instant::now();
    }

    /// 暂停指示条距离自动隐藏还剩多久；不在暂停态时返回 None。
    pub fn pause_overlay_remaining(&self) -> Option<Duration> {
        if self.active && self.paused {
            Some(
                PAUSE_OVERLAY_HIDE_AFTER
                    .saturating_sub(self.overlay_poked_at.elapsed()),
            )
        } else {
            None
        }
    }

    /// 只有明确收到“主窗口未聚焦”才停止；None（平台尚未上报）不误停。
    pub fn should_stop_on_focus(&self, focused: Option<bool>) -> bool {
        self.active && focused == Some(false)
    }

    // 重置计时（打开面板、切模式、手动操作后调用）。
    pub fn reset(&mut self) {
        let now = Instant::now();
        self.last_tick = now;
        self.last_page_advance = now;
        self.overlay_poked_at = now;
    }

    // 定时翻页方式：到达翻页间隔返回 `true`（调用方跳到下一页边界）。
    pub fn tick_paged(&mut self, prefs: &AutoReadPreferences) -> bool {
        if !self.running() {
            self.last_page_advance = Instant::now();
            return false;
        }
        let elapsed = self.last_page_advance.elapsed().as_secs_f32();
        if elapsed >= prefs.page_interval_seconds as f32 {
            self.last_page_advance = Instant::now();
            true
        } else {
            false
        }
    }

    /// 连续滚动速度：偏好值本身就是像素/秒（2–100 px/s，与 xaocen 和新界面文案一致）。
    pub fn scroll_pixels_per_second(prefs: &AutoReadPreferences) -> f32 {
        prefs.vertical_speed as f32
    }

    // 连续滚动方式：返回本帧应向下滚动的像素增量（正值 → pending_scroll 增大）。
    pub fn tick_scroll(&mut self, prefs: &AutoReadPreferences) -> f32 {
        let now = Instant::now();
        // 低帧率（软件渲染）时也保持平均速度；上限只用于避免休眠恢复后瞬间大跳。
        // 限制偶发卡顿时的一次性跳变；按 60fps 节奏绘制，速度仍由真实 dt 决定。
        let dt = (now - self.last_tick).as_secs_f32().min(0.10);
        self.last_tick = now;
        if !self.running() {
            return 0.0;
        }
        let px_per_sec = Self::scroll_pixels_per_second(prefs);
        px_per_sec * dt
    }

    /// 剩余多少秒翻页（用于信息栏倒计时展示）。
    pub fn seconds_until_page(&self, prefs: &AutoReadPreferences) -> f32 {
        (prefs.page_interval_seconds as f32 - self.last_page_advance.elapsed().as_secs_f32())
            .max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 对齐 xaocen `_toggleAutoRead`：空闲→开始，运行→暂停（不丢会话），暂停→继续。
    /// 停止由控制条 / 设置里的「停止」按钮负责。
    #[test]
    fn toggle_matches_xaocen_semantics() {
        let mut a = AutoRead::new();
        assert!(!a.active && !a.running());
        a.toggle();
        assert!(a.active && a.running(), "空闲点自动 → 开始");
        a.toggle();
        assert!(a.active && a.paused && !a.running(), "运行中点自动 → 暂停");
        a.toggle();
        assert!(a.active && !a.paused && a.running(), "暂停中点自动 → 继续");
        a.stop();
        assert!(!a.active && !a.paused, "停止后回到空闲");
        // 停止后再点自动重新开始。
        a.toggle();
        assert!(a.active && a.running());
    }

    #[test]
    fn auto_overlay_hides_with_chrome_while_running() {
        let mut a = AutoRead::new();
        a.toggle();
        assert!(a.overlay_visible(true));
        assert!(!a.overlay_visible(false), "运行中应随 chrome 自动隐藏");
        a.pause();
        assert!(a.overlay_visible(false), "暂停时仍保留继续/停止入口");
        a.stop();
        assert!(!a.overlay_visible(true));
    }

    #[test]
    fn paused_overlay_hides_after_three_seconds_and_can_be_woken() {
        let mut a = AutoRead::new();
        a.toggle();
        a.pause();
        assert!(a.overlay_visible(false), "刚暂停仍显示指示条");
        a.overlay_poked_at = Instant::now() - PAUSE_OVERLAY_HIDE_AFTER;
        assert!(!a.overlay_visible(false), "暂停满 3 秒自动隐藏");
        a.poke_overlay();
        assert!(a.overlay_visible(false), "用户操作后重新显示并重新计时");
    }

    #[test]
    fn focus_loss_stops_autoread_but_unknown_focus_does_not() {
        let mut a = AutoRead::new();
        a.toggle();
        assert!(!a.should_stop_on_focus(None));
        assert!(!a.should_stop_on_focus(Some(true)));
        assert!(a.should_stop_on_focus(Some(false)));
        a.stop();
        assert!(!a.should_stop_on_focus(Some(false)));
    }

    #[test]
    fn vertical_speed_is_pixels_per_second_and_scrolls_downward() {
        let mut p = AutoReadPreferences::default();
        p.vertical_speed = 25;
        assert_eq!(AutoRead::scroll_pixels_per_second(&p), 25.0);
        p.vertical_speed = 100;
        assert_eq!(AutoRead::scroll_pixels_per_second(&p), 100.0);
        let mut a = AutoRead::new();
        a.active = true;
        a.paused = false;
        a.reset();
        // last_tick 是私有字段；通过短暂等待后 tick 验证增量为正（向下滚动）。
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(a.tick_scroll(&p) > 0.0, "连续滚动必须返回正增量向下走");
        a.pause();
        assert_eq!(a.tick_scroll(&p), 0.0, "暂停后不应移动");
    }
}
