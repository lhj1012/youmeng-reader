//! 自动阅读状态机：分页模式按秒翻页、滚动模式按速度平滑推进。
//! 纯计时逻辑，不依赖绘制；由阅读页每帧调用 `tick_*` 取得是否翻页 / 滚动增量。

use std::time::Instant;

use youmeng_core::prefs_ext::AutoReadPreferences;

pub struct AutoRead {
    pub active: bool,
    last_tick: Instant,
    last_page_advance: Instant,
}

impl Default for AutoRead {
    fn default() -> Self {
        Self {
            active: false,
            last_tick: Instant::now(),
            last_page_advance: Instant::now(),
        }
    }
}

impl AutoRead {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle(&mut self) {
        self.active = !self.active;
        self.reset();
    }

    /// 重置计时（打开面板、切模式、手动操作后调用）。
    pub fn reset(&mut self) {
        let now = Instant::now();
        self.last_tick = now;
        self.last_page_advance = now;
    }

    /// 分页模式：到达翻页间隔返回 `true`（调用方翻到下一页）。
    pub fn tick_paged(&mut self, prefs: &AutoReadPreferences) -> bool {
        if !self.active {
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

    /// 滚动模式：返回本帧应滚动的像素增量（速度 2–100 -> 约 8–400 px/s）。
    pub fn tick_scroll(&mut self, prefs: &AutoReadPreferences) -> f32 {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;
        if !self.active {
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
