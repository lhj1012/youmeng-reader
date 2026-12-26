//! Windows 外壳：任务栏按钮与系统托盘。
//!
//! 实现直接对齐 xaocen `windows/runner/win32_window.cpp`：
//! - 托盘图标归主窗口所有，`NIM_ADD` 注册、`WM_DESTROY` 删除；
//! - `TaskbarCreated` 时先删后加；
//! - `WS_EX_TOOLWINDOW / WS_EX_APPWINDOW` 控制任务栏按钮；
//! - 托盘左键恢复窗口，右键「显示 / 隐藏 / 退出」。
//! - 右上角 X 由 app 层拦下（改为隐藏到托盘）；真正退出走托盘菜单或老板键。
//! - 老板键：系统级全局热键（`RegisterHotKey`），动作可配「隐藏到托盘 / 退出应用」。
//!
//! 非 Windows 平台为 no-op。

use youmeng_core::prefs_ext::BossKeyPrefs;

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
/// 老板键设置的 app_settings KV 键（JSON）。
pub const KEY_BOSS_KEY: &str = "boss_key.v1";

/// egui `Key::name()` → Win32 虚拟键码（VK）。
///
/// 只开放「带修饰键也不会撞普通输入」的键：字母、数字、F1–F24、Space 与几个导航键。
pub fn vk_for_key_name(name: &str) -> Option<u32> {
    let name = name.trim();
    let bytes = name.as_bytes();
    if bytes.len() == 1 {
        let c = bytes[0];
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as u32);
        }
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as u32);
        }
    }
    if let Some(rest) = name.strip_prefix('F') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }
    match name {
        "Space" => Some(0x20),
        "Insert" => Some(0x2D),
        "Delete" => Some(0x2E),
        "Home" => Some(0x24),
        "End" => Some(0x23),
        "PageUp" => Some(0x21),
        "PageDown" => Some(0x22),
        _ => None,
    }
}

/// 修饰键 → Win32 `fsModifiers`（含 `MOD_NOREPEAT`：按住不重复触发）。
pub fn win_modifiers(ctrl: bool, alt: bool, shift: bool) -> u32 {
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const MOD_NOREPEAT: u32 = 0x4000;
    let mut m = 0u32;
    if alt {
        m |= MOD_ALT;
    }
    if ctrl {
        m |= MOD_CONTROL;
    }
    if shift {
        m |= MOD_SHIFT;
    }
    m | MOD_NOREPEAT
}

/// 老板键注册状态（给设置页显示）：`None` = 未启用；`Some(Ok(组合键))` = 已生效；
/// `Some(Err(原因))` = 未生效（键不支持 / 被占用）。
pub fn boss_key_status() -> Option<Result<String, String>> {
    #[cfg(windows)]
    {
        imp::boss_status()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// 把主窗口隐藏到托盘（右上角 X 与老板键「隐藏」都走这里）。
///
/// 用 `Minimized(true)` 而不是 `Visible(false)` / 裸 `ShowWindow(SW_HIDE)`：
/// 本应用本来就用 WS_EX_TOOLWINDOW 隐藏任务栏按钮，最小化后窗口从屏幕与任务栏一起消失，
/// 用户看到的效果就是「藏到托盘」；而最小化是 winit 正常跟踪的窗口状态 ——
/// 裸 SW_HIDE 会让它的事件循环空转（实测隐藏后持续吃满一个核），
/// `Visible(false)` 在部分时序下也会（隐藏/绘制竞争）。
pub fn hide_to_tray(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    #[cfg(windows)]
    imp::balloon_hidden_to_tray();
}

/// 老板键在窗口过程里**只登记意图**，真正的隐藏/退出放到下一帧做。
///
/// 直接在 `WM_HOTKEY` 处理里 `ShowWindow(SW_HIDE)` 会把窗口藏在它自己的消息处理里，
/// 实测会让 eframe 的事件循环空转（隐藏后仍持续吃满一个核）。延后一帧再隐藏则完全正常。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossAction {
    Hide,
    Quit,
}

/// 取走老板键待执行动作（每帧调用一次）。
pub fn take_boss_action() -> Option<BossAction> {
    #[cfg(windows)]
    {
        imp::take_boss_action()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// 请求退出（真正关闭应用）。下一帧由 app 放行关闭请求。
pub fn request_quit() {
    #[cfg(windows)]
    imp::request_quit();
}

/// 录制老板键时用的「临时停用」副本（保留键名与动作，只把 enabled 关掉）。
pub fn suspended(boss: &BossKeyPrefs) -> BossKeyPrefs {
    BossKeyPrefs {
        enabled: false,
        ..boss.clone()
    }
}

/// 取走「确实要退出」的标记（托盘菜单退出、老板键「退出应用」会置位）。
pub fn take_quit_request() -> bool {
    #[cfg(windows)]
    {
        imp::take_quit_request()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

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

    pub fn apply(&mut self, hwnd: isize, prefs: WindowShellPrefs, boss: &BossKeyPrefs) {
        if hwnd == 0 {
            return;
        }
        let prefs = prefs.sanitized();
        #[cfg(windows)]
        {
            // 老板键：内部按「目标组合键」去重，值没变时每帧只做一次原子比较。
            imp::apply_boss_key(hwnd, boss);
        }
        #[cfg(not(windows))]
        {
            let _ = boss;
        }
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
    const WM_HOTKEY: u32 = 0x0312;

    /// 老板键热键 id（RegisterHotKey 的 id 需在 0x0000..0xBFFF 内）。
    const HOTKEY_BOSS: i32 = 0x6001;
    const NIM_MODIFY: u32 = 1;
    const NIF_INFO: u32 = 0x10;
    const NIIF_INFO: u32 = 0x1;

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
    /// 已生效的老板键组合：`(mods << 16) | vk`，0 = 未注册。
    static BOSS_REGISTERED: AtomicU32 = AtomicU32::new(0);
    /// 上一次尝试注册的组合（失败也算「试过」，避免每帧重试刷屏）。
    static BOSS_TRIED: AtomicU32 = AtomicU32::new(0);
    /// 老板键动作：false = 隐藏到托盘，true = 退出应用。
    static BOSS_IS_QUIT: AtomicBool = AtomicBool::new(false);
    /// 「确实退出」标记：托盘菜单退出 / 老板键退出会置位，app 层据此放行关闭。
    static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);
    /// 托盘气泡只提示一次（避免每次隐藏都弹）。
    static BALLOON_SHOWN: AtomicBool = AtomicBool::new(false);
    /// 老板键登记的动作：0 = 无，1 = 隐藏到托盘，2 = 退出应用。
    static PENDING_ACTION: AtomicU32 = AtomicU32::new(0);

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
        fn RegisterHotKey(hwnd: Hwnd, id: i32, fs_modifiers: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: Hwnd, id: i32) -> i32;
        fn InvalidateRect(hwnd: Hwnd, rect: *const c_void, erase: i32) -> i32;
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

    /// 托盘气泡提示（只在第一次隐藏到托盘时弹一次）。
    unsafe fn balloon_once(title: &str, text: &str) {
        if !TRAY_ADDED.load(Ordering::Acquire) {
            return;
        }
        if BALLOON_SHOWN.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut data = fill_nid("Youmeng Reader");
        data.u_flags = NIF_INFO;
        data.dw_info_flags = NIIF_INFO;
        for (i, u) in text.encode_utf16().take(255).enumerate() {
            data.sz_info[i] = u;
        }
        for (i, u) in title.encode_utf16().take(63).enumerate() {
            data.sz_info_title[i] = u;
        }
        let _ = Shell_NotifyIconW(NIM_MODIFY, &mut data);
    }

    /// 隐藏到托盘后弹一次气泡（隐藏动作本身由 app 层用 ViewportCommand 完成）。
    pub fn balloon_hidden_to_tray() {
        unsafe {
            balloon_once(
                "已隐藏到托盘",
                "Youmeng Reader 仍在后台运行，点托盘图标可重新打开",
            );
        }
        crate::diag::log_line("shell: hidden to tray");
    }

    pub fn take_quit_request() -> bool {
        QUIT_REQUESTED.swap(false, Ordering::AcqRel)
    }

    pub fn request_quit() {
        QUIT_REQUESTED.store(true, Ordering::Release);
    }

    pub fn take_boss_action() -> Option<super::BossAction> {
        match PENDING_ACTION.swap(0, Ordering::AcqRel) {
            1 => Some(super::BossAction::Hide),
            2 => Some(super::BossAction::Quit),
            _ => None,
        }
    }

    /// 老板键注册状态（设置页显示用）。
    pub fn boss_status() -> Option<Result<String, String>> {
        let want = BOSS_TRIED.load(Ordering::Acquire);
        if want == 0 && BOSS_REGISTERED.load(Ordering::Acquire) == 0 {
            return None;
        }
        let registered = BOSS_REGISTERED.load(Ordering::Acquire);
        if registered == 0 {
            return Some(Err(BOSS_ERROR
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .unwrap_or_else(|| "老板键未生效".to_string())));
        }
        Some(Ok(BOSS_LABEL.lock().ok().and_then(|g| g.clone()).unwrap_or_default()))
    }

    /// 老板键注册错误（最近一次失败原因）。
    static BOSS_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    /// 已生效组合键的可读文本（给设置页显示）。
    static BOSS_LABEL: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

    /// 按设置注册 / 注销老板键。值没变时每帧只做一次原子比较。
    pub fn apply_boss_key(hwnd: Hwnd, boss: &youmeng_core::prefs_ext::BossKeyPrefs) {
        use youmeng_core::prefs_ext::BossKeyAction;
        BOSS_IS_QUIT.store(
            matches!(boss.action, BossKeyAction::Quit),
            Ordering::Release,
        );
        let (want, err) = if boss.enabled {
            match super::vk_for_key_name(&boss.key) {
                Some(vk) if boss.has_modifier() => {
                    let mods = super::win_modifiers(boss.ctrl, boss.alt, boss.shift);
                    (Some((mods, vk)), None)
                }
                Some(_) => (
                    None,
                    Some("老板键至少要有一个修饰键（Ctrl / Alt / Shift）".to_string()),
                ),
                None => (
                    None,
                    Some(format!(
                        "不支持的按键「{}」：可用 A-Z、0-9、F1-F12、Space 等",
                        boss.key
                    )),
                ),
            }
        } else {
            (None, None)
        };
        let want_key = match want {
            Some((mods, vk)) => (mods << 16) | (vk & 0xFFFF),
            None => 0,
        };
        if BOSS_TRIED.swap(want_key, Ordering::AcqRel) == want_key {
            // 目标没变：保留上次结果（含失败原因），不再重复注册。
            return;
        }
        unsafe {
            if BOSS_REGISTERED.load(Ordering::Acquire) != 0 {
                let _ = UnregisterHotKey(hwnd, HOTKEY_BOSS);
                BOSS_REGISTERED.store(0, Ordering::Release);
            }
            let mut final_err = err;
            if let Some((mods, vk)) = want {
                let ok = RegisterHotKey(hwnd, HOTKEY_BOSS, mods, vk);
                if ok != 0 {
                    BOSS_REGISTERED.store(want_key, Ordering::Release);
                    if let Ok(mut g) = BOSS_LABEL.lock() {
                        *g = Some(boss.label());
                    }
                    crate::diag::log_line(&format!("shell: boss key registered ({})", boss.label()));
                } else {
                    final_err = Some(format!(
                        "组合键 {} 注册失败（可能已被其它程序占用）",
                        boss.label()
                    ));
                    crate::diag::log_line(&format!(
                        "shell: RegisterHotKey failed ({})",
                        boss.label()
                    ));
                }
            } else if boss.enabled {
                crate::diag::log_line("shell: boss key not registered (invalid combo)");
            } else {
                crate::diag::log_line("shell: boss key disabled");
            }
            if let Ok(mut g) = BOSS_ERROR.lock() {
                *g = final_err;
            }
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
                    // 交给 app 用 ViewportCommand 隐藏（裸 SW_HIDE 会让事件循环空转）。
                    PENDING_ACTION.store(1, Ordering::Release);
                    PostMessageW(hwnd, WM_NULL, 0, 0);
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
                TRAY_EXIT_COMMAND => {
                    // 真的退出：置位标记，app 层收到 close 请求时才会放行。
                    QUIT_REQUESTED.store(true, Ordering::Release);
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    return 0;
                }
                _ => {}
            },
            WM_HOTKEY => {
                if wparam as i32 == HOTKEY_BOSS {
                    if BOSS_IS_QUIT.load(Ordering::Acquire) {
                        // 退出：置位后直接发 WM_CLOSE。即使窗口已隐藏也能走到（不依赖下一帧）。
                        crate::diag::log_line("shell: boss key -> quit");
                        QUIT_REQUESTED.store(true, Ordering::Release);
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    } else {
                        // 隐藏：登记意图由下一帧执行（裸 SW_HIDE 会让事件循环空转）。
                        crate::diag::log_line("shell: boss key -> hide to tray");
                        PENDING_ACTION.store(1, Ordering::Release);
                        PostMessageW(hwnd, WM_NULL, 0, 0);
                        InvalidateRect(hwnd, null(), 0);
                    }
                    return 0;
                }
            }
            WM_DESTROY => {
                unsafe {
                    if BOSS_REGISTERED.swap(0, Ordering::AcqRel) != 0 {
                        let _ = UnregisterHotKey(hwnd, HOTKEY_BOSS);
                    }
                }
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

    #[test]
    fn boss_key_vk_mapping_covers_common_keys() {
        assert_eq!(vk_for_key_name("K"), Some(0x4B));
        assert_eq!(vk_for_key_name("k"), Some(0x4B), "小写也要能映射");
        assert_eq!(vk_for_key_name("0"), Some(0x30));
        assert_eq!(vk_for_key_name("F9"), Some(0x78));
        assert_eq!(vk_for_key_name("F12"), Some(0x7B));
        assert_eq!(vk_for_key_name("Space"), Some(0x20));
        // 会劫持普通输入的键不开放。
        assert_eq!(vk_for_key_name("Escape"), None);
        assert_eq!(vk_for_key_name("F25"), None);
        assert_eq!(vk_for_key_name(""), None);
        assert_eq!(vk_for_key_name("Ctrl"), None);
    }

    #[test]
    fn win_modifiers_pack_flags_with_norepeat() {
        const MOD_ALT: u32 = 0x0001;
        const MOD_CONTROL: u32 = 0x0002;
        const MOD_SHIFT: u32 = 0x0004;
        const MOD_NOREPEAT: u32 = 0x4000;
        assert_eq!(
            win_modifiers(true, true, false),
            MOD_NOREPEAT | MOD_ALT | MOD_CONTROL
        );
        assert_eq!(win_modifiers(false, false, false), MOD_NOREPEAT);
        assert_eq!(win_modifiers(false, false, true), MOD_NOREPEAT | MOD_SHIFT);
    }

    #[test]
    fn suspended_boss_key_keeps_combo_but_disabled() {
        let b = BossKeyPrefs {
            enabled: true,
            ..Default::default()
        };
        let s = suspended(&b);
        assert!(!s.enabled, "录制期间必须临时注销热键");
        assert_eq!(s.key, b.key);
        assert_eq!(s.action, b.action);
        assert_eq!(s.label(), b.label());
    }
}
