//! 性能偏好：Windows 进程优先级与可选硬件 OpenGL。
//!
//! - `priority_boost`：默认开启。调用 `SetPriorityClass(ABOVE_NORMAL_PRIORITY_CLASS)`，
//!   让阅读器在后台程序较多时优先得到 CPU 时间；关闭则恢复 `NORMAL_PRIORITY_CLASS`。
//! - `hardware_gl`：默认关闭（保持兼容性）。开启后下一次启动不再强制 llvmpipe，
//!   交由 Mesa 选择 D3D12 硬件后端。命令行 `--hardware` 与 `YOUMENG_GL=hardware`
//!   仍可显式覆盖；软件渲染启动脚本可强制回退。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerformancePreferences {
    pub priority_boost: bool,
    pub hardware_gl: bool,
}

impl Default for PerformancePreferences {
    fn default() -> Self {
        Self {
            priority_boost: true,
            hardware_gl: false,
        }
    }
}

pub const KEY_PRIORITY_BOOST: &str = "performance.priority_boost";
pub const KEY_HARDWARE_GL: &str = "performance.hardware_gl";

pub fn load(store: &youmeng_core::store::Store) -> PerformancePreferences {
    let d = PerformancePreferences::default();
    PerformancePreferences {
        priority_boost: store
            .get_app_json::<bool>(KEY_PRIORITY_BOOST)
            .ok()
            .flatten()
            .unwrap_or(d.priority_boost),
        hardware_gl: store
            .get_app_json::<bool>(KEY_HARDWARE_GL)
            .ok()
            .flatten()
            .unwrap_or(d.hardware_gl),
    }
}

/// 只读取启动时需要的硬件 GL 标志；库打不开时保持软件默认。
pub fn hardware_gl_from_store(store: &youmeng_core::store::Store) -> bool {
    store
        .get_app_json::<bool>(KEY_HARDWARE_GL)
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// 立即应用进程优先级。非 Windows 为 no-op。
pub fn apply_process_priority(boost: bool) {
    #[cfg(windows)]
    {
        windows::set_priority(boost);
    }
    #[cfg(not(windows))]
    let _ = boost;
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
    const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn SetPriorityClass(process: *mut c_void, priority_class: u32) -> i32;
        fn GetPriorityClass(process: *mut c_void) -> u32;
    }

    pub fn set_priority(boost: bool) {
        let class = if boost {
            ABOVE_NORMAL_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        };
        unsafe {
            let process = GetCurrentProcess();
            let ok = SetPriorityClass(process, class);
            let actual = GetPriorityClass(process);
            crate::diag::log_line(&format!(
                "performance: SetPriorityClass(0x{class:08X}) -> ok={} actual=0x{actual:08X}",
                ok != 0
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_prefer_cpu_priority_but_stable_software_gl() {
        let d = PerformancePreferences::default();
        assert!(d.priority_boost);
        assert!(!d.hardware_gl);
    }

    #[test]
    fn preferences_round_trip_through_store() {
        let store = youmeng_core::store::Store::open_in_memory().unwrap();
        let p = PerformancePreferences {
            priority_boost: false,
            hardware_gl: true,
        };
        store.set_app_json(KEY_PRIORITY_BOOST, &p.priority_boost).unwrap();
        store.set_app_json(KEY_HARDWARE_GL, &p.hardware_gl).unwrap();
        assert_eq!(load(&store), p);
        assert!(hardware_gl_from_store(&store));
    }
}
