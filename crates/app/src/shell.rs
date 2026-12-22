//! Windows 外壳：任务栏按钮与系统托盘。
//!
//! 实现直接对齐 xaocen `windows/runner/win32_window.cpp`：
//! - 托盘图标归主窗口所有，`NIM_ADD` 注册、`WM_DESTROY` 删除；
//! - `TaskbarCreated` 时先删后加；
//! - `WS_EX_TOOLWINDOW / WS_EX_APPWINDOW` 控制任务栏按钮；
//! - 托盘左键恢复窗口，右键「显示 / 隐藏 / 退出」。
//!
//! 非 Windows 平台为 no-op。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowShellPrefs {
    pub show_taskbar: bool,
    pub show_tray: bool,
}

impl Default for WindowShellPrefs {
    fn default() -> Self {
        Self {
            show_taskbar: false,
            show_tray: true,
        }
    }
}

impl WindowShellPrefs {
    pub fn sanitized(mut self) -> Self {
        if !self.show_taskbar && !self.show_tray {
            self.show_taskbar = false;
            self.show_tray = true;
        }
        self
    }

    pub fn has_recovery_entry(&self) -> bool {
        self.show_taskbar || self.show_tray
    }
}

pub const KEY_SHOW_TASKBAR: &str = "window.show_taskbar";
pub const KEY_SHOW_TRAY: &str = "window.show_tray";

pub fn load(store: &youmeng_core::store::Store) -> WindowShellPrefs {
    WindowShellPrefs {
        show_taskbar: store
            .get_app_json::<bool>(KEY_SHOW_TASKBAR)
            .ok()
            .flatten()
            .unwrap_or(false),
        show_tray: store
            .get_app_json::<bool>(KEY_SHOW_TRAY)
            .ok()
            .flatten()
            .unwrap_or(true),
    }
    .sanitized()
}

pub struct ShellController {
    applied: Option<(isize, bool, bool)>,
    /// 上次修正任务栏样式的时刻（用于节流，避免窗口反复闪烁）。
    last_style_fix: Option<std::time::Instant>,
    #[cfg(windows)]
    tray_added: bool,
    #[cfg(windows)]
    taskbar_removed: bool,
}

impl Default for ShellController {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellController {
    pub fn new() -> Self {
        Self {
            applied: None,
            last_style_fix: None,
            #[cfg(windows)]
            tray_added: false,
            #[cfg(windows)]
            taskbar_removed: false,
        }
    }

    pub fn apply(&mut self, hwnd: isize, prefs: WindowShellPrefs) {
        if hwnd == 0 {
            return;
        }
        let prefs = prefs.sanitized();
        #[cfg(windows)]
        {
            // 每帧校验窗口实际扩展样式（GetWindowLongPtr 开销可忽略）：
            // winit 启动早期可能覆盖首帧设置的样式，缓存 key 相同也必须重设。
            // 但若样式被外部反复改写，每帧重设会造成窗口闪烁 —— 因此加节流：
            // 两次重设之间至少间隔 1 秒。
            let key = (hwnd, prefs.show_taskbar, prefs.show_tray);
            if self.applied == Some(key) && imp::taskbar_style_matches(hwnd, prefs.show_taskbar) {
                return;
            }
            let now = std::time::Instant::now();
            let throttled = self
                .last_style_fix
                .map(|t| now.duration_since(t) < std::time::Duration::from_secs(1))
                .unwrap_or(false);
            if throttled && self.applied == Some(key) {
                return;
            }
            self.last_style_fix = Some(now);
        }
        #[cfg(windows)]
        imp::apply(hwnd, prefs, &mut self.tray_added, &mut self.taskbar_removed);
        #[cfg(not(windows))]
        let _ = prefs;
        self.applied = Some((hwnd, prefs.show_taskbar, prefs.show_tray));
    }

    pub fn current_hwnd(&self) -> Option<isize> {
        self.applied.map(|(hwnd, _, _)| hwnd)
    }
}

impl Drop for ShellController {
    fn drop(&mut self) {
        #[cfg(windows)]
        imp::cleanup(self.tray_added, self.taskbar_removed);
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::ptr::null;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

    use super::WindowShellPrefs;

    type Hwnd = isize;
    type Hicon = isize;
    type Hmenu = isize;
    type Hinstance = isize;
    type Hcursor = isize;
    type Hbr = isize;

    const WM_NULL: u32 = 0x0000;
    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007B;

    const TRAY_CALLBACK: u32 = 0x8000 + 42;
    const TRAY_SHOW_COMMAND: usize = 0x5001;
    const TRAY_HIDE_COMMAND: usize = 0x5002;
    const TRAY_EXIT_COMMAND: usize = 0x5003;
    const TRAY_SUBCLASS_ID: usize = 0x5841_4F43;

    const NIN_SELECT: u32 = 0x0400;
    const NIN_KEYSELECT: u32 = 0x0401;
    const NIM_ADD: u32 = 0;
    const NIM_DELETE: u32 = 2;
    const NIM_SETVERSION: u32 = 4;
    const NOTIFYICON_VERSION_4: u32 = 4;
    const NIF_MESSAGE: u32 = 0x01;
    const NIF_ICON: u32 = 0x02;
    const NIF_TIP: u32 = 0x04;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_APPWINDOW: isize = 0x0004_0000;
    const SWP_NOMOVE_NOSIZE_NOZORDER_NOACTIVATE_FRAMECHANGED: u32 = 0x0037;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const IDI_APPLICATION: usize = 32512;

    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_DESIRED: AtomicBool = AtomicBool::new(false);
    static TRAY_ADDED: AtomicBool = AtomicBool::new(false);
    static SUBCLASS_INSTALLED: AtomicBool = AtomicBool::new(false);
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: Hwnd,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: Hicon,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: Guid,
        h_balloon_icon: Hicon,
    }

    type SubclassProc = unsafe extern "system" fn(
        Hwnd,
        u32,
        usize,
        isize,
        usize,
        usize,
    ) -> isize;

    #[link(name = "user32")]
    extern "system" {
        fn LoadIconW(instance: Hinstance, name: *const u16) -> Hicon;
        fn CreatePopupMenu() -> Hmenu;
        fn AppendMenuW(menu: Hmenu, flags: u32, id: usize, item: *const u16) -> i32;
        fn TrackPopupMenu(
            menu: Hmenu,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: Hwnd,
            rect: *const c_void,
        ) -> i32;
        fn DestroyMenu(menu: Hmenu) -> i32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn RegisterWindowMessageW(name: *const u16) -> u32;
        fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
        fn SetWindowPos(
            hwnd: Hwnd,
            after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Hinstance;
    }

    #[link(name = "comctl32")]
    extern "system" {
        fn SetWindowSubclass(
            hwnd: Hwnd,
            proc: SubclassProc,
            id: usize,
            ref_data: usize,
        ) -> i32;
        fn RemoveWindowSubclass(hwnd: Hwnd, proc: SubclassProc, id: usize) -> i32;
        fn DefSubclassProc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn fill_nid(tip: &str) -> NotifyIconDataW {
        let mut data: NotifyIconDataW = std::mem::zeroed();
        data.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
        data.hwnd = MAIN_HWND.load(Ordering::Acquire);
        data.u_id = 1;
        data.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.u_callback_message = TRAY_CALLBACK;
        let mut icon = LoadIconW(GetModuleHandleW(null()), 1 as *const u16);
        if icon == 0 {
            icon = LoadIconW(0, IDI_APPLICATION as *const u16);
        }
        data.h_icon = icon;
        for (i, u) in tip.encode_utf16().take(127).enumerate() {
            data.sz_tip[i] = u;
        }
        data
    }

    /// xaocen `AddTrayIcon`：只认 NIM_ADD 成功，不做隐藏窗口或固定 GUID 兜底。
    unsafe fn add_tray_icon() -> bool {
        if TRAY_ADDED.load(Ordering::Acquire) {
            return true;
        }
        let mut data = fill_nid("Youmeng Reader");
        if Shell_NotifyIconW(NIM_ADD, &mut data) == 0 {
            crate::diag::log_line("shell: tray NIM_ADD failed");
            return false;
        }
        data.u_timeout_or_version = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &mut data);
        TRAY_ADDED.store(true, Ordering::Release);
        crate::diag::log_line("shell: tray icon added (main HWND)");
        true
    }

    /// xaocen `RemoveTrayIcon`：主窗口销毁或设置关闭时删除。
    unsafe fn remove_tray_icon() {
        if !TRAY_ADDED.swap(false, Ordering::AcqRel) {
            return;
        }
        let mut data = fill_nid("Youmeng Reader");
        data.u_flags = 0;
        let _ = Shell_NotifyIconW(NIM_DELETE, &mut data);
        crate::diag::log_line("shell: tray icon removed");
    }

    unsafe fn show_main_window() {
        let hwnd = MAIN_HWND.load(Ordering::Acquire);
        if hwnd == 0 {
            return;
        }
        ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(hwnd);
    }

    unsafe fn hide_main_window() {
        let hwnd = MAIN_HWND.load(Ordering::Acquire);
        if hwnd != 0 {
            ShowWindow(hwnd, SW_HIDE);
        }
    }

    unsafe fn show_tray_menu(owner: Hwnd) {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return;
        }
        let show = wide("显示主窗口");
        let hide = wide("隐藏主窗口");
        let exit = wide("退出 Youmeng Reader");
        AppendMenuW(menu, 0, TRAY_SHOW_COMMAND, show.as_ptr());
        AppendMenuW(menu, 0, TRAY_HIDE_COMMAND, hide.as_ptr());
        AppendMenuW(menu, 0, TRAY_EXIT_COMMAND, exit.as_ptr());
        let mut pt = Point { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);
        SetForegroundWindow(owner);
        TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, owner, null());
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }

    unsafe extern "system" fn main_window_subclass(
        hwnd: Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
        _id: usize,
        _ref_data: usize,
    ) -> isize {
        let taskbar_created = TASKBAR_CREATED.load(Ordering::Acquire);
        if taskbar_created != 0 && msg == taskbar_created {
            if TRAY_DESIRED.load(Ordering::Acquire) {
                remove_tray_icon();
                let _ = add_tray_icon();
            }
            return 0;
        }
        match msg {
            TRAY_CALLBACK => {
                let event = (lparam as u32) & 0xFFFF;
                match event {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT | NIN_KEYSELECT => {
                        show_main_window()
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_tray_menu(hwnd),
                    _ => {}
                }
                return 0;
            }
            WM_COMMAND => match wparam & 0xFFFF {
                TRAY_SHOW_COMMAND => {
                    show_main_window();
                    return 0;
                }
                TRAY_HIDE_COMMAND => {
                    hide_main_window();
                    return 0;
                }
                TRAY_EXIT_COMMAND => {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    return 0;
                }
                _ => {}
            },
            WM_DESTROY => {
                remove_tray_icon();
                SUBCLASS_INSTALLED.store(false, Ordering::Release);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    unsafe fn install_main_subclass() {
        if SUBCLASS_INSTALLED.load(Ordering::Acquire) {
            return;
        }
        let hwnd = MAIN_HWND.load(Ordering::Acquire);
        let created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        TASKBAR_CREATED.store(created, Ordering::Release);
        let ok = SetWindowSubclass(hwnd, main_window_subclass, TRAY_SUBCLASS_ID, 0);
        SUBCLASS_INSTALLED.store(ok != 0, Ordering::Release);
        if ok == 0 {
            crate::diag::log_line("shell: SetWindowSubclass failed");
        }
    }

    /// 读取主窗口实际扩展样式，判断任务栏按钮当前是否已是目标状态。
    pub fn taskbar_style_matches(hwnd: isize, show_taskbar: bool) -> bool {
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let has_tool = style & WS_EX_TOOLWINDOW != 0;
            let has_app = style & WS_EX_APPWINDOW != 0;
            if show_taskbar {
                !has_tool && has_app
            } else {
                has_tool && !has_app
            }
        }
    }

    /// xaocen `SetShellVisibility` 的任务栏样式部分。
    ///
    /// 注意：这里**不能**用 SW_HIDE/SW_SHOW 切换（会闪一下窗口，用户会看到闪烁）。
    /// 只改扩展样式 + SWP_FRAMECHANGED 即可让任务栏按钮消失/出现。
    unsafe fn set_taskbar_button(show: bool) {
        let hwnd = MAIN_HWND.load(Ordering::Acquire);
        if hwnd == 0 {
            return;
        }
        let mut style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if show {
            style &= !WS_EX_TOOLWINDOW;
            style |= WS_EX_APPWINDOW;
        } else {
            style &= !WS_EX_APPWINDOW;
            style |= WS_EX_TOOLWINDOW;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        SetWindowPos(
            hwnd,
            0,
            0,
            0,
            0,
            0,
            SWP_NOMOVE_NOSIZE_NOZORDER_NOACTIVATE_FRAMECHANGED,
        );
    }

    pub fn apply(
        hwnd: isize,
        prefs: WindowShellPrefs,
        tray_added: &mut bool,
        taskbar_removed: &mut bool,
    ) {
        MAIN_HWND.store(hwnd, Ordering::Release);
        unsafe {
            TRAY_DESIRED.store(prefs.show_tray, Ordering::Release);
            if prefs.show_tray {
                install_main_subclass();
                if !*tray_added {
                    let ok = add_tray_icon();
                    *tray_added = ok;
                    if !ok {
                        // 与 xaocen 相同：注册失败时保留任务栏恢复入口。
                        set_taskbar_button(true);
                        *taskbar_removed = false;
                        return;
                    }
                }
            } else if *tray_added {
                remove_tray_icon();
                *tray_added = false;
            }

            // 关键：不依赖缓存 key，直接校验窗口的实际扩展样式。
            // winit 在启动早期会重建/重设窗口样式，若只按"设置没变就跳过"，
            // 首帧设置的 TOOLWINDOW 会被覆盖，导致重启后任务栏按钮仍然显示。
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let has_tool = style & WS_EX_TOOLWINDOW != 0;
            let has_app = style & WS_EX_APPWINDOW != 0;
            let style_matches = if prefs.show_taskbar {
                !has_tool && has_app
            } else {
                has_tool && !has_app
            };
            if !style_matches || prefs.show_taskbar == *taskbar_removed {
                set_taskbar_button(prefs.show_taskbar);
                *taskbar_removed = !prefs.show_taskbar;
                crate::diag::log_line(&format!(
                    "shell: taskbar button {} (style validated)",
                    if prefs.show_taskbar { "shown" } else { "hidden" }
                ));
            }
        }
    }

    pub fn cleanup(tray_added: bool, taskbar_removed: bool) {
        unsafe {
            TRAY_DESIRED.store(false, Ordering::Release);
            if tray_added {
                remove_tray_icon();
            }
            if taskbar_removed {
                set_taskbar_button(true);
            }
            if SUBCLASS_INSTALLED.load(Ordering::Acquire) {
                let hwnd = MAIN_HWND.load(Ordering::Acquire);
                if hwnd != 0 {
                    let _ = RemoveWindowSubclass(hwnd, main_window_subclass, TRAY_SUBCLASS_ID);
                }
                SUBCLASS_INSTALLED.store(false, Ordering::Release);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_sanitize_keep_tray_recovery() {
        let d = WindowShellPrefs::default();
        assert!(!d.show_taskbar);
        assert!(d.show_tray);
        assert!(d.has_recovery_entry());
        let fixed = WindowShellPrefs {
            show_taskbar: false,
            show_tray: false,
        }
        .sanitized();
        assert!(!fixed.show_taskbar);
        assert!(fixed.show_tray);
    }
}
