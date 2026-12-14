//! 自动阅读状态机：定时翻页 / 连续滚动两种驱动方式，暂停 / 继续 / 停止。
//! 纯计时逻辑，不依赖绘制；由阅读页每帧调用 `tick_*` 取得是否翻页 / 滚动增量。

use std::time::Instant;

use youmeng_core::prefs_ext::AutoReadPreferences;

pub struct AutoRead {
    pub active: bool,
    /// 暂停：仍处于自动阅读会话（控制条保留），但不推进。
    pub paused: bool,
    last_tick: Instant,
    last_page_advance: Instant,
}

impl Default for AutoRead {
    fn default() -> Self {
        Self {
            active: false,
            paused: false,
            last_tick: Instant::now(),
            last_page_advance: Instant::now(),
        }
    }
}

impl AutoRead {
    pub fn new() -> Self {
        Self::default()
    }

    /// 开 / 关切换（底部「自动」按钮与快捷键用）。
    pub fn toggle(&mut self) {
        if self.active {
            self.stop();
        } else {
            self.active = true;
            self.paused = false;
            self.reset();
        }
    }

    /// 暂停（保留会话，控制条继续显示）。
    pub fn pause(&mut self) {
        if self.active {
            self.paused = true;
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

    // 重置计时（打开面板、切模式、手动操作后调用）。
    pub fn reset(&mut self) {
        let now = Instant::now();
        self.last_tick = now;
        self.last_page_advance = now;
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

    // 连续滚动方式：返回本帧应滚动的像素增量（速度 2–100 -> 约 8–400 px/s）。
    pub fn tick_scroll(&mut self, prefs: &AutoReadPreferences) -> f32 {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;
        if !self.running() {
            return 0.0;
        }
        let px_per_sec = prefs.vertical_speed as f32 * 4.0;
        px_per_sec * dt
    }

    /// 剩余多少秒翻页（用于信息栏倒计时展示）。
    pub fn seconds_until_page(&self, prefs: &AutoReadPreferences) -> f32 {
        (prefs.page_interval_seconds as f32 - self.last_page_advance.elapsed().as_secs_f32())
            .max(0.0)
    }
}
