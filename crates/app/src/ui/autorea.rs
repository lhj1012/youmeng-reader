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
    /// 下一帧的**绝对**截止时刻（帧节奏用）。
    ///
    /// 用绝对时刻而不是「从现在起等多久」：egui 的 `request_repaint_after` 内部会减去
    /// `predicted_dt`（它被夹到 ≥1/60s），于是 25ms 的请求实际只等 8ms，
    /// 帧率就会从 40fps 变成 270fps（实测单核 595%）。用绝对截止时间 + 补偿
    /// `predicted_dt`（见 `capabilities::frame_wait`）才能真正锁住帧率。
    next_due: Instant,
}

pub const PAUSE_OVERLAY_HIDE_AFTER: Duration = Duration::from_secs(3);
/// 自动阅读的帧间隔下限（60fps）。
pub const MIN_FRAME_DELAY: Duration = Duration::from_micros(16_667);
/// 自动阅读时两帧之间的最大间隔（4fps 下限，暂停态兜底）。
pub const MAX_FRAME_DELAY: Duration = Duration::from_millis(250);
/// 连续滚动的固定帧间隔：**恒定 60fps**。
///
/// 位移仍然按真实 dt 累加（`tick_scroll`），所以帧率与速度解耦：
/// 50px/s 时每帧只移动 0.83px（亚像素，肉眼是连续下移），100px/s 时 1.7px。
/// 恒定 60fps 而不是「几帧一停」，是因为软件渲染下帧率越低越容易被看成台阶。
pub const SCROLL_FRAME: Duration = MIN_FRAME_DELAY;

impl Default for AutoRead {
    fn default() -> Self {
        Self {
            active: false,
            paused: false,
            last_tick: Instant::now(),
            last_page_advance: Instant::now(),
            overlay_poked_at: Instant::now(),
            next_due: Instant::now(),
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
        self.next_due = now;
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
        // 位移只由真实 dt 与速度决定，帧率由 [`Self::next_frame_wait`] 决定，两者解耦：
        // 掉帧时单帧位移变大，平均速度不变（60fps 下 50px/s 每帧移动 0.83px）。
        let dt = raw.min(MAX_FRAME_DELAY.as_secs_f32() * 2.0);
        let px_per_sec = Self::scroll_pixels_per_second(prefs);
        px_per_sec * dt
    }

    /// 一帧的目标间隔：
    /// - 连续滚动：恒定 [`SCROLL_FRAME`]（60fps）；
    /// - 定时翻页：等到「该翻页的那一刻」，中间一帧都不画（实测单核 ~2%）。
    pub fn frame_target(&self, prefs: &AutoReadPreferences, view_mode: ReaderViewMode) -> Duration {
        match view_mode {
            ReaderViewMode::Paged => {
                // 多给 4ms：避免刚好差一点点没到间隔，白画一帧又等一轮。
                let remain = self.seconds_until_page(prefs).max(0.0) + 0.004;
                Duration::from_secs_f32(remain).clamp(MIN_FRAME_DELAY, Duration::from_secs(3600))
            }
            ReaderViewMode::Scroll => SCROLL_FRAME,
        }
    }

    /// 下一帧应该在多久之后重绘（**绝对节拍**，不含 egui 内部会减掉的 `predicted_dt`）。
    ///
    /// 为什么不用「从现在起等 X」：egui 的 `Context::request_repaint_after` 会先做
    /// `delay.saturating_sub(predicted_dt)`，而 `predicted_dt` 被夹到 ≥1/60s。
    /// 于是请求 25ms 实际只等 8ms，帧率从 40fps 变成 270fps（实测单核 595%）。
    /// 这里改成维护一个绝对截止时刻：每调用一次就 +一帧，返回「离截止还剩多久」，
    /// 调用方再把 `predicted_dt` 加回去抵消那次减法（见 `reader::request_next_frame`），
    /// 这样每帧的**绘制起点**严格落在 16.667ms 的网格上，帧率真正锁死 60fps。
    pub fn next_frame_wait(
        &mut self,
        prefs: &AutoReadPreferences,
        view_mode: ReaderViewMode,
    ) -> Duration {
        if !self.running() {
            return MAX_FRAME_DELAY;
        }
        let target = self.frame_target(prefs, view_mode);
        let now = Instant::now();
        match view_mode {
            // 定时翻页：目标本身随时间收缩（`seconds_until_page`），无需维护网格。
            ReaderViewMode::Paged => {
                self.next_due = now + target;
                target
            }
            // 连续滚动：固定网格（每 `target` 一个点）。落在网格上就等下一个点；
            // 因为输入事件提前画了一帧时，等待时间自然变短，而网格本身不被推动
            // —— 否则每多画一帧就把节拍往后推一帧，滚动会一顿一顿的。
            ReaderViewMode::Scroll => {
                if self.next_due <= now {
                    // 首次 / 落后（卡顿、拖窗口）：跳到 now 之后的下一个网格点，
                    // **不补帧**（补帧就是帧率风暴）。
                    let behind = now.duration_since(self.next_due).as_secs_f32();
                    let steps = (behind / target.as_secs_f32()).floor() as u32 + 1;
                    self.next_due += target * steps;
                }
                self.next_due - now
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
        let d = a.frame_target(&p, ReaderViewMode::Paged);
        assert!(d >= Duration::from_secs(9), "未到翻页时刻不该频繁重绘，实得 {d:?}");
        // 走到翻页时刻：立刻要一帧去翻页。
        a.last_page_advance = Instant::now() - Duration::from_secs(10);
        let d2 = a.frame_target(&p, ReaderViewMode::Paged);
        assert!(d2 <= Duration::from_millis(30), "到达翻页时刻应立即重绘，实得 {d2:?}");
        // 暂停 / 停止：不需要高频重绘。
        a.pause();
        assert_eq!(a.next_frame_wait(&p, ReaderViewMode::Paged), MAX_FRAME_DELAY);
        a.stop();
        assert_eq!(a.next_frame_wait(&p, ReaderViewMode::Scroll), MAX_FRAME_DELAY);
    }

    /// 连续滚动：与速度无关，恒定 60fps（位移按真实 dt 累加，慢速时每帧 <1px）。
    #[test]
    fn scroll_mode_targets_constant_60fps() {
        let mut p = AutoReadPreferences::default();
        let mut a = AutoRead::new();
        a.toggle();
        for speed in [2u32, 10, 40, 100] {
            p.vertical_speed = speed;
            assert_eq!(
                a.frame_target(&p, ReaderViewMode::Scroll),
                SCROLL_FRAME,
                "{speed}px/s 也应恒定 60fps"
            );
            // 每帧位移 = 速度 x 16.7ms：最快 100px/s 也只有 1.67px（顺滑）。
            let px = speed as f32 * SCROLL_FRAME.as_secs_f32();
            assert!(px <= 1.7, "{speed}px/s 每帧 {px}px 太多，会看出台阶");
        }
    }

    /// 绝对节拍：首帧等满一帧；之后等待时间自动扣掉已流逝的时间，节拍不漂移；
    /// 落后时重新起拍而不补帧（否则就是帧率风暴）。
    #[test]
    fn next_frame_wait_keeps_absolute_cadence() {
        let mut p = AutoReadPreferences::default();
        let mut a = AutoRead::new();
        a.toggle();
        let first = a.next_frame_wait(&p, ReaderViewMode::Scroll);
        assert!(
            (first.as_secs_f32() - SCROLL_FRAME.as_secs_f32()).abs() < 0.002,
            "首帧应等满一帧，实得 {first:?}"
        );
        // 「画了一帧」花掉 6ms 后再问：等待时间相应缩短，绝对节拍不漂移。
        std::thread::sleep(Duration::from_millis(6));
        let second = a.next_frame_wait(&p, ReaderViewMode::Scroll);
        assert!(
            second < first
                && second >= Duration::from_millis(6)
                && second <= Duration::from_millis(12),
            "应剩约 10ms，实得 {second:?}"
        );
        // 落后 200ms（窗口被拖动等）：对齐到下一个网格点，等待时间在一个帧间隔之内，
        // 且**不补帧**（不会连画好几帧）。
        std::thread::sleep(Duration::from_millis(200));
        let third = a.next_frame_wait(&p, ReaderViewMode::Scroll);
        assert!(
            !third.is_zero() && third <= SCROLL_FRAME,
            "落后时应对齐到下一个网格点（0 < wait <= 一帧），实得 {third:?}"
        );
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
