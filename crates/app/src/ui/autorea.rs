//! 自动阅读状态机：定时翻页 / 连续滚动两种驱动方式，暂停 / 继续 / 停止。
//! 纯计时逻辑，不依赖绘制；由阅读页每帧调用 `tick_*` 取得是否翻页 / 滚动增量。

use std::time::{Duration, Instant};

use youmeng_core::prefs_ext::{AutoReadPreferences, ReaderViewMode};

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
/// 定时翻页时两帧之间的最小间隔（翻页瞬间需要一帧）。
pub const MIN_FRAME_DELAY: Duration = Duration::from_micros(16_667);
/// 自动阅读时两帧之间的最大间隔（4fps 下限，暂停态兜底）。
pub const MAX_FRAME_DELAY: Duration = Duration::from_millis(250);
/// 连续滚动的目标帧间隔：每帧约移动 [`SCROLL_PX_PER_FRAME`] 像素，
/// 因此帧间隔 = 2 / 速度，并夹在 [`SCROLL_DELAY_MIN`]..=[`SCROLL_DELAY_MAX`]。
///
/// 为什么下限是 100ms（10fps）而不是 30fps：软件渲染（Mesa llvmpipe）下一次
/// 整窗重绘要 17–22ms CPU，60fps 就是 590% 单核占用。实测 33ms 间隔时 eframe
/// 会退化成「能画多快画多快」（59fps / 132%）；100ms 起才真正限流（约 26%）。
/// 10fps 下 50px/s 每帧移动 5px，肉眼是连续下移，不会顿跳。
pub const SCROLL_PX_PER_FRAME: f32 = 2.0;
/// 连续滚动的最密帧间隔（10fps 上限）。
pub const SCROLL_DELAY_MIN: Duration = Duration::from_millis(100);
/// 连续滚动的最稀帧间隔（6fps 下限）。
pub const SCROLL_DELAY_MAX: Duration = Duration::from_millis(167);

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
        let raw = (now - self.last_tick).as_secs_f32();
        self.last_tick = now;
        if !self.running() {
            return 0.0;
        }
        // 休眠 / 挂起恢复后的一次性大间隔不该把正文推走一大段：超过 1 秒视为「刚醒」，本帧不推进。
        if raw > 1.0 {
            return 0.0;
        }
        // 低帧率（软件渲染）时也保持平均速度：速度只由真实 dt 决定，帧率由
        // [`Self::next_frame_delay`] 决定，两者解耦。
        let dt = raw.min(MAX_FRAME_DELAY.as_secs_f32() * 2.0);
        let px_per_sec = Self::scroll_pixels_per_second(prefs);
        px_per_sec * dt
    }

    /// 下一帧应该在多久之后重绘（自动阅读的帧节奏）。
    ///
    /// 旧实现固定 `request_repaint_after(16ms)`：即使「定时翻页」中间画面完全不动，
    /// 也要每秒重绘 60 次整窗（软件渲染下 960×720 窗口实测 ~590% 单核占用）。
    /// 现在按「这一帧到底需不需要画面变化」来算：
    /// - 定时翻页：只等到「该翻页的那一刻」，中间一帧都不用画（实测降到 ~0%）；
    /// - 连续滚动：等到「够移动 [`SCROLL_PX_PER_FRAME`] 像素」的时刻（1.5px/帧），
    ///   速度越快帧越密（上限 30fps），越慢帧越稀（下限 6fps）。
    pub fn next_frame_delay(
        &self,
        prefs: &AutoReadPreferences,
        view_mode: ReaderViewMode,
    ) -> Duration {
        if !self.running() {
            return MAX_FRAME_DELAY;
        }
        match view_mode {
            ReaderViewMode::Paged => {
                // 多给 4ms：避免刚好差一点点没到间隔，白画一帧又等一轮。
                let remain = self.seconds_until_page(prefs).max(0.0) + 0.004;
                Duration::from_secs_f32(remain).clamp(MIN_FRAME_DELAY, Duration::from_secs(3600))
            }
            ReaderViewMode::Scroll => {
                let speed = prefs.vertical_speed.max(1) as f32;
                Duration::from_secs_f32(SCROLL_PX_PER_FRAME / speed)
                    .clamp(SCROLL_DELAY_MIN, SCROLL_DELAY_MAX)
            }
        }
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

    /// 定时翻页：中间画面完全不动，只在翻页那一刻需要一帧（CPU 占用从「60fps 常亮」降到接近 0）。
    #[test]
    fn paged_mode_waits_until_page_turn() {
        let mut p = AutoReadPreferences::default();
        p.page_interval_seconds = 10;
        let mut a = AutoRead::new();
        a.toggle();
        let d = a.next_frame_delay(&p, ReaderViewMode::Paged);
        assert!(d >= Duration::from_secs(9), "未到翻页时刻不该频繁重绘，实得 {d:?}");
        // 走到翻页时刻：立刻要一帧去翻页。
        a.last_page_advance = Instant::now() - Duration::from_secs(10);
        let d2 = a.next_frame_delay(&p, ReaderViewMode::Paged);
        assert!(d2 <= Duration::from_millis(30), "到达翻页时刻应立即重绘，实得 {d2:?}");
        // 暂停 / 停止：不再需要高频重绘。
        a.pause();
        assert_eq!(a.next_frame_delay(&p, ReaderViewMode::Paged), MAX_FRAME_DELAY);
        a.stop();
        assert_eq!(a.next_frame_delay(&p, ReaderViewMode::Scroll), MAX_FRAME_DELAY);
    }

    /// 连续滚动：帧间隔 = 移动 2 像素所需时间（夹在 6–10fps），速度越快帧越密、越慢帧越稀。
    #[test]
    fn scroll_mode_frame_delay_follows_speed() {
        let mut p = AutoReadPreferences::default();
        let mut a = AutoRead::new();
        a.toggle();
        p.vertical_speed = 100;
        let fast = a.next_frame_delay(&p, ReaderViewMode::Scroll);
        p.vertical_speed = 20;
        let mid = a.next_frame_delay(&p, ReaderViewMode::Scroll);
        p.vertical_speed = 2;
        let slow = a.next_frame_delay(&p, ReaderViewMode::Scroll);
        assert!(fast <= mid && mid < slow, "速度越慢帧间隔越大: {fast:?} {mid:?} {slow:?}");
        assert!(fast >= SCROLL_DELAY_MIN && slow <= SCROLL_DELAY_MAX);
        // 20px/s：2px / 20px/s = 100ms/帧（10fps，每帧 2 像素）。
        assert!(
            (mid.as_secs_f32() - 0.100).abs() < 0.005,
            "20px/s 应约 100ms/帧，实得 {mid:?}"
        );
        // 100px/s：2px / 100px/s = 20ms < 100ms 下限 → 夹到 100ms（每帧 10 像素）。
        assert_eq!(fast, SCROLL_DELAY_MIN);
        // 2px/s：750ms > 167ms 上限 → 夹到 167ms（约 6fps）。
        assert_eq!(slow, SCROLL_DELAY_MAX);
        // 默认速度 40px/s：2px / 40px/s = 50ms → 夹到 100ms（10fps，每帧 4 像素）。
        p.vertical_speed = AutoReadPreferences::default().vertical_speed;
        let default_delay = a.next_frame_delay(&p, ReaderViewMode::Scroll);
        assert_eq!(default_delay, SCROLL_DELAY_MIN);
        // 关键回归：任何速度下帧间隔都不小于 100ms —— 低于这个值 eframe 会退化成
        // 「能画多快画多快」（实测 59fps / 132% 单核），这正是旧版 CPU 打满的原因。
        for speed in [2u32, 5, 10, 20, 40, 60, 80, 100] {
            p.vertical_speed = speed;
            let d = a.next_frame_delay(&p, ReaderViewMode::Scroll);
            assert!(
                d >= SCROLL_DELAY_MIN && d <= SCROLL_DELAY_MAX,
                "{speed}px/s 的帧间隔 {d:?} 超出 100..=167ms"
            );
        }
    }

    /// 平均速度必须与帧率无关：帧间隔变大时单帧位移同比变大。
    #[test]
    fn scroll_speed_is_independent_of_frame_rate() {
        let mut p = AutoReadPreferences::default();
        p.vertical_speed = 20;
        let mut a = AutoRead::new();
        a.toggle();
        // 模拟「上一帧在 200ms 前」：期望位移 = 20px/s * 0.2s = 4px。
        a.last_tick = Instant::now() - Duration::from_millis(200);
        let d = a.tick_scroll(&p);
        assert!((d - 4.0).abs() < 0.4, "200ms 应走约 4px，实得 {d}");
        // 休眠恢复：间隔 2 秒视为「刚醒」，本帧不推进（不把正文推走一大段）。
        a.last_tick = Instant::now() - Duration::from_secs(2);
        assert_eq!(a.tick_scroll(&p), 0.0);
    }
}
