//! Windows 阅读常亮：`SetThreadExecutionState` 的实际应用与智能超时判定。

use std::time::Duration;
use youmeng_core::settings::ScreenAwakeMode;

pub fn should_keep_awake(
    mode: ScreenAwakeMode,
    idle: Duration,
    inactivity_minutes: u32,
) -> bool {
    match mode {
        ScreenAwakeMode::FollowSystem => false,
        ScreenAwakeMode::WhileReading => true,
        ScreenAwakeMode::Smart => idle < Duration::from_secs(inactivity_minutes.max(1) as u64 * 60),
    }
}

/// 在阅读页每帧调用；只有状态变化时才调用 Win32，避免每帧系统调用。
pub fn apply(mode: ScreenAwakeMode, idle: Duration, inactivity_minutes: u32) {
    set(should_keep_awake(mode, idle, inactivity_minutes));
}

/// 离开阅读页或退出应用时恢复系统电源策略。
pub fn reset() {
    set(false);
}

#[cfg(windows)]
fn set(awake: bool) {
    use std::sync::atomic::{AtomicU8, Ordering};
    static STATE: AtomicU8 = AtomicU8::new(0);
    let desired = if awake { 2 } else { 1 };
    if STATE.swap(desired, Ordering::AcqRel) == desired {
        return;
    }
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }
    let flags = if awake {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    unsafe {
        let _ = SetThreadExecutionState(flags);
    }
}

#[cfg(not(windows))]
fn set(_awake: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn awake_modes_follow_real_idle_timeout() {
        assert!(!should_keep_awake(ScreenAwakeMode::FollowSystem, Duration::ZERO, 30));
        assert!(should_keep_awake(ScreenAwakeMode::WhileReading, Duration::from_secs(9999), 30));
        assert!(should_keep_awake(ScreenAwakeMode::Smart, Duration::from_secs(60), 30));
        assert!(!should_keep_awake(ScreenAwakeMode::Smart, Duration::from_secs(31 * 60), 30));
        assert!(!should_keep_awake(ScreenAwakeMode::Smart, Duration::from_secs(60), 0));
    }
}
