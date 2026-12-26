//! 阶段 2 的 app 级设置：应用主题、Windows 按键绑定、AutoRead 速度、本书阅读模式。
//!
//! 这些设置不属于 `ReaderPreferences` 的 45 个字段（那 45 项是“阅读偏好”，存
//! `reader_preferences` 表、每本书一行），而是放在 `app_settings` KV 表：
//! - `app.themeMode`                     应用主题（system / light / dark）
//! - `reader.inputBindings.windows.v1`   7 个 `ReaderCommand` 的键位绑定（JSON）
//! - `reader.autoRead.preferences.v1`    AutoRead 纵向速度 / 分页间隔（JSON）
//! - `reader.viewMode.<item_id>`         本书阅读模式（paged / scroll，逐本存 KV）
//!
//! 本模块只放**纯数据 + 序列化**，不触达 egui，便于 core 单测。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::settings::ThemeMode;

/// `app_settings` KV 键：应用主题模式。
pub const KV_APP_THEME_MODE: &str = "app.themeMode";
/// `app_settings` KV 键：Windows 按键绑定（JSON）。
pub const KV_INPUT_BINDINGS_WINDOWS: &str = "reader.inputBindings.windows.v1";
/// `app_settings` KV 键：AutoRead 偏好（JSON）。
pub const KV_AUTO_READ: &str = "reader.autoRead.preferences.v1";

/// 本书阅读模式的 KV 键（逐本）。
pub fn kv_view_mode(item_id: i64) -> String {
    format!("reader.viewMode.{item_id}")
}

/// 阅读器命令（可绑定按键）。7 个，与 Flutter 端一致。
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ReaderCommand {
    PreviousPage,
    NextPage,
    PreviousChapter,
    NextChapter,
    ToggleReaderControls,
    OpenToc,
    ToggleAutoRead,
}

impl ReaderCommand {
    /// 稳定顺序（UI 列表、默认绑定都按此顺序）。
    pub const ALL: [ReaderCommand; 7] = [
        ReaderCommand::PreviousPage,
        ReaderCommand::NextPage,
        ReaderCommand::PreviousChapter,
        ReaderCommand::NextChapter,
        ReaderCommand::ToggleReaderControls,
        ReaderCommand::OpenToc,
        ReaderCommand::ToggleAutoRead,
    ];

    /// 人类可读名称。
    pub fn label(self) -> &'static str {
        match self {
            ReaderCommand::PreviousPage => "上一页",
            ReaderCommand::NextPage => "下一页",
            ReaderCommand::PreviousChapter => "上一章",
            ReaderCommand::NextChapter => "下一章",
            ReaderCommand::ToggleReaderControls => "显示/隐藏控制栏",
            ReaderCommand::OpenToc => "打开目录",
            ReaderCommand::ToggleAutoRead => "切换自动阅读",
        }
    }

    /// 默认键名（与 egui `Key` 的 `Debug` 名称一致，便于录制回写）。
    pub fn default_key(self) -> &'static str {
        match self {
            ReaderCommand::PreviousPage => "ArrowLeft",
            ReaderCommand::NextPage => "ArrowRight",
            ReaderCommand::PreviousChapter => "PageUp",
            ReaderCommand::NextChapter => "PageDown",
            ReaderCommand::ToggleReaderControls => "Tab",
            ReaderCommand::OpenToc => "T",
            ReaderCommand::ToggleAutoRead => "R",
        }
    }
}

/// 7 个命令 -> 键名 的绑定表（JSON 序列化为对象）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputBindings {
    pub bindings: BTreeMap<ReaderCommand, String>,
}

impl Default for InputBindings {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        for cmd in ReaderCommand::ALL {
            bindings.insert(cmd, cmd.default_key().to_string());
        }
        Self { bindings }
    }
}

impl InputBindings {
    /// 取某命令当前绑定；缺失时回退默认键。
    pub fn binding(&self, cmd: ReaderCommand) -> String {
        self.bindings
            .get(&cmd)
            .cloned()
            .unwrap_or_else(|| cmd.default_key().to_string())
    }

    /// 某命令的全部绑定键。字符串里以英文逗号分隔，保持旧 JSON 格式兼容。
    pub fn keys(&self, cmd: ReaderCommand) -> Vec<String> {
        self.binding(cmd)
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// 追加一个绑定键；已存在时不重复。
    pub fn add(&mut self, cmd: ReaderCommand, key: impl Into<String>) {
        let key = key.into();
        let mut keys = self.keys(cmd);
        if !keys.iter().any(|k| k == &key) {
            keys.push(key);
        }
        self.bindings.insert(cmd, keys.join(","));
    }

    /// 改绑某命令。
    pub fn set(&mut self, cmd: ReaderCommand, key: impl Into<String>) {
        self.bindings.insert(cmd, key.into());
    }

    /// 恢复全部默认绑定。
    pub fn restore_defaults(&mut self) {
        *self = Self::default();
    }
}

/// AutoRead 偏好：纵向滚动速度与分页模式下的翻页间隔。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoReadPreferences {
    /// 纵向速度（2–100）。
    pub vertical_speed: u32,
    /// 分页间隔秒数（5–120）。
    pub page_interval_seconds: u32,
}

impl AutoReadPreferences {
    pub const SPEED_MIN: u32 = 2;
    pub const SPEED_MAX: u32 = 100;
    pub const INTERVAL_MIN: u32 = 5;
    pub const INTERVAL_MAX: u32 = 120;

    /// 钳到合法范围。
    pub fn clamped(mut self) -> Self {
        self.vertical_speed = self.vertical_speed.clamp(Self::SPEED_MIN, Self::SPEED_MAX);
        self.page_interval_seconds = self
            .page_interval_seconds
            .clamp(Self::INTERVAL_MIN, Self::INTERVAL_MAX);
        self
    }
}

impl Default for AutoReadPreferences {
    fn default() -> Self {
        Self {
            vertical_speed: 40,
            page_interval_seconds: 30,
        }
    }
}

/// 本书阅读模式（滚动 / 分页）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReaderViewMode {
    #[default]
    Paged,
    Scroll,
}

/// 老板键动作：藏起来还是直接退出。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BossKeyAction {
    /// 把主窗口隐藏到系统托盘（应用继续在后台运行）。
    #[default]
    Hide,
    /// 直接关闭应用（与托盘菜单「退出」等价）。
    Quit,
}

impl BossKeyAction {
    pub fn label(self) -> &'static str {
        match self {
            BossKeyAction::Hide => "隐藏到托盘",
            BossKeyAction::Quit => "退出应用",
        }
    }
}

/// 老板键（系统级全局热键）设置。
///
/// 组合键 = 修饰键（Ctrl / Alt / Shift）+ 一个普通键；`key` 用 egui `Key::name()`
/// 的写法（"K" / "F9" / "Space" …），由 app 层翻译成 Win32 虚拟键码。
/// 默认开启、`Ctrl+Alt+K`、「隐藏到托盘」；注册失败（组合键被占用）时设置页会显示原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BossKeyPrefs {
    pub enabled: bool,
    pub key: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub action: BossKeyAction,
}

impl Default for BossKeyPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            key: "K".to_string(),
            ctrl: true,
            alt: true,
            shift: false,
            action: BossKeyAction::Hide,
        }
    }
}

impl BossKeyPrefs {
    /// 是否带修饰键。系统级热键必须带修饰键，否则会劫持普通输入。
    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.shift
    }

    /// 是否真的会注册（启用 + 有修饰键 + 键名非空）。
    pub fn is_effective(&self) -> bool {
        self.enabled && self.has_modifier() && !self.key.trim().is_empty()
    }

    /// 组合键文本，例如 `Ctrl+Alt+K`。
    pub fn label(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        let key = if self.key.trim().is_empty() {
            "?"
        } else {
            self.key.trim()
        };
        if parts.is_empty() {
            key.to_string()
        } else {
            format!("{}+{key}", parts.join("+"))
        }
    }

    /// 修掉无效值：键名空 → 回默认 K；没有修饰键 → 补齐 Ctrl+Alt（否则热键无效）。
    pub fn sanitized(mut self) -> Self {
        if self.key.trim().is_empty() {
            self.key = "K".to_string();
        }
        if !self.has_modifier() {
            self.ctrl = true;
            self.alt = true;
        }
        self
    }
}

impl ReaderViewMode {
    pub fn label(self) -> &'static str {
        match self {
            ReaderViewMode::Paged => "定时翻页",
            ReaderViewMode::Scroll => "连续滚动",
        }
    }
}

/// app 级设置的内存聚合（持久化仍分散在各自 KV 键）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme_mode: ThemeMode,
    pub input_bindings: InputBindings,
    pub auto_read: AutoReadPreferences,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            input_bindings: InputBindings::default(),
            auto_read: AutoReadPreferences::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_list_has_seven_in_stable_order() {
        assert_eq!(ReaderCommand::ALL.len(), 7);
        assert_eq!(ReaderCommand::ALL[0], ReaderCommand::PreviousPage);
        for cmd in ReaderCommand::ALL {
            assert!(!cmd.label().is_empty());
            assert!(!cmd.default_key().is_empty());
        }
    }

    #[test]
    fn input_bindings_default_and_restore() {
        let mut b = InputBindings::default();
        assert_eq!(b.binding(ReaderCommand::NextPage), "ArrowRight");
        b.set(ReaderCommand::NextPage, "L");
        assert_eq!(b.binding(ReaderCommand::NextPage), "L");
        // 序列化 -> 反序列化保持改绑结果。
        let json = serde_json::to_string(&b).unwrap();
        let back: InputBindings = serde_json::from_str(&json).unwrap();
        assert_eq!(b, back);
        assert_eq!(back.binding(ReaderCommand::NextPage), "L");
        // 恢复默认。
        b.restore_defaults();
        assert_eq!(b.binding(ReaderCommand::NextPage), "ArrowRight");
    }

    #[test]
    fn one_command_accepts_multiple_keys_and_keeps_json_compatible() {
        let mut b = InputBindings::default();
        b.add(ReaderCommand::NextPage, "L");
        b.add(ReaderCommand::NextPage, "Space");
        b.add(ReaderCommand::NextPage, "L");
        assert_eq!(b.keys(ReaderCommand::NextPage), vec!["ArrowRight", "L", "Space"]);
        let json = serde_json::to_string(&b).unwrap();
        let back: InputBindings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.keys(ReaderCommand::NextPage), b.keys(ReaderCommand::NextPage));
        b.set(ReaderCommand::NextPage, "N");
        assert_eq!(b.keys(ReaderCommand::NextPage), vec!["N"]);
        b.set(ReaderCommand::NextPage, "");
        assert!(b.keys(ReaderCommand::NextPage).is_empty());
    }

    #[test]
    fn auto_read_defaults_and_clamp() {
        let a = AutoReadPreferences::default();
        assert_eq!(a.vertical_speed, 40);
        assert_eq!(a.page_interval_seconds, 30);
        let out = AutoReadPreferences {
            vertical_speed: 1,
            page_interval_seconds: 999,
        }
        .clamped();
        assert_eq!(out.vertical_speed, AutoReadPreferences::SPEED_MIN);
        assert_eq!(out.page_interval_seconds, AutoReadPreferences::INTERVAL_MAX);
        // JSON round-trip。
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<AutoReadPreferences>(&json).unwrap(), a);
    }

    #[test]
    fn view_mode_default_is_paged() {
        assert_eq!(ReaderViewMode::default(), ReaderViewMode::Paged);
        assert_eq!(kv_view_mode(12), "reader.viewMode.12");
    }

    #[test]
    fn app_settings_bundle_roundtrip() {
        let mut s = AppSettings::default();
        s.theme_mode = ThemeMode::Dark;
        s.input_bindings.set(ReaderCommand::OpenToc, "O");
        s.auto_read.vertical_speed = 66;
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<AppSettings>(&json).unwrap(), s);
    }

    #[test]
    fn boss_key_defaults_and_label() {
        let b = BossKeyPrefs::default();
        assert!(b.enabled, "默认开启（开箱即用；被占用时设置页会显示原因）");
        assert_eq!(b.label(), "Ctrl+Alt+K");
        assert!(b.is_effective());
        assert_eq!(b.action.label(), "隐藏到托盘");
        // 关掉开关就不注册（也不会与其它程序抢热键）。
        let off = BossKeyPrefs {
            enabled: false,
            ..b.clone()
        };
        assert!(!off.is_effective());
    }

    #[test]
    fn boss_key_sanitized_adds_modifier_and_key() {
        let bad = BossKeyPrefs {
            enabled: true,
            key: "  ".to_string(),
            ctrl: false,
            alt: false,
            shift: false,
            action: BossKeyAction::Quit,
        };
        let fixed = bad.sanitized();
        assert_eq!(fixed.key, "K");
        assert!(fixed.has_modifier(), "没有修饰键必须补齐，否则会劫持普通输入");
        assert!(fixed.is_effective());
        assert_eq!(fixed.label(), "Ctrl+Alt+K");
    }

    #[test]
    fn boss_key_json_is_forward_compatible() {
        // 只有部分字段的旧 JSON：其余用默认值补齐（#[serde(default)]）。
        let p: BossKeyPrefs =
            serde_json::from_str(r#"{"enabled": true, "key": "F9"}"#).unwrap();
        assert!(p.enabled);
        assert_eq!(p.label(), "Ctrl+Alt+F9");
        assert_eq!(p.action, BossKeyAction::Hide);
        let json = serde_json::to_string(&BossKeyPrefs::default()).unwrap();
        assert_eq!(serde_json::from_str::<BossKeyPrefs>(&json).unwrap(), BossKeyPrefs::default());
    }
}
