# Youmeng Reader · Rust 重写工程地基（MVP 垂直切片）

把 Flutter 阅读器重写成 Rust 的**工程骨架 + 可运行垂直切片**。当前阶段目标不是完整阅读器，
而是先把「纯逻辑核心（core）+ egui 前端（app）」的骨架、数据模型、持久化、分页语义和
Windows 原生构建入口立起来，作为后续逐步替换的工程地基。

- 纯核心逻辑 `youmeng-core` 与 GUI 完全解耦，可单测、可无头运行；
- 前端 `youmeng-app` 用 egui/eframe 0.29，跑通「书架 → 导入 TXT → 阅读 → Aa 设置实时重排」；
- 提供一份 `windows-2022` 原生 CI，用来验证 MuPDF 能否在 MSVC 下编译（下一步接入 PDF）。


> **当前版本：v1.0.4** · Windows x64 绿色包见 GitHub Releases。

## v1.0.4 更新（老板键 + X 按钮改成隐藏到托盘）

- **老板键（系统级全局热键）**：`我的 → 设置 → 窗口与托盘` 新增「老板键」卡片。
  - 默认开启、**Ctrl+Alt+K**；在任何窗口下按下立刻生效（不是只有阅读器窗口有效）。
  - 动作二选一：**隐藏到托盘**（应用继续后台运行）/ **退出应用**（等于托盘菜单「退出」）。
  - 组合键可重录：点「录制」后按下 `Ctrl / Alt / Shift + A-Z / 0-9 / F1-F12 / Space`，Esc 取消；
    必须带修饰键（避免劫持普通输入）；录制期间旧热键临时注销，不会误触发。
  - 状态行显示「已生效：Ctrl+Alt+K → 隐藏到托盘」；被其它程序占用时显示失败原因。
- **右上角 X 不再直接退出**：点击 X = 隐藏到托盘，并在第一次隐藏时给一个托盘气泡提示。
  想真正退出请用托盘右键菜单「退出 Youmeng Reader」，或把老板键设成「退出应用」。
  若把托盘图标关掉（只剩任务栏入口），X 仍会直接退出 —— 否则窗口藏起来就找不回来。
- 隐藏方式用 winit 的「最小化」而不是裸 `ShowWindow(SW_HIDE)`：本应用本来就用
  `WS_EX_TOOLWINDOW` 隐藏任务栏按钮，最小化后窗口从屏幕与任务栏一起消失；而裸 SW_HIDE
  会让 winit 的事件循环空转（实测隐藏后仍吃满一个核），最小化则完全静止
  （实测隐藏态 **0.00s CPU / 4s**）。托盘左键 / 「显示主窗口」用 `SW_RESTORE` 恢复。
- 设置持久化：`app_settings.boss_key.v1`（JSON）；关掉开关就不注册，不抢其它程序的热键。

## v1.0.3 更新（自动阅读恒定 60fps）

v1.0.2 把「按秒翻页 / 向下滚动」的帧率降到了按需，但滚动模式只有 6~10fps，看得出台阶。
这一版把帧率**锁死 60fps**，同时把 CPU 再降下来：

- **根因**：egui 的 `Context::request_repaint_after` 内部会先做
  `delay.saturating_sub(predicted_dt)`，而 `predicted_dt` 被夹到 ≥1/60s。
  于是「请求 25ms」实际只等 8ms，帧率变成「能画多快画多快」（实测 270fps / 单核 595%）。
- **绝对节拍 + 补偿**：自动阅读维护一个绝对截止时刻（每帧 +16.667ms 的网格），
  返回「离下一个网格点还剩多久」，调用方再把 `predicted_dt` 加回去抵消那次减法。
  实测帧间隔 **16.67ms（60.0fps，抖动 <0.1ms）**，输入事件提前画的那一帧不会把节拍推后。
- **连续滚动恒定 60fps**：位移仍按真实 dt 累加，所以速度与帧率解耦 ——
  50px/s 时每帧移动 0.83px（亚像素，连续下移），100px/s 时 1.7px。
  逐帧截图实测 6/6 帧正文区域都在变化。
- **限制 llvmpipe 光栅化线程**：默认按核数开线程，每帧的线程栅栏同步是纯开销。
  按核数取 1/2/3 线程（12 核 → 3）：同一帧 960×720 文本，12 线程 23.5ms CPU / 3.7ms 墙钟，
  3 线程 15ms CPU / 5.5ms 墙钟 —— 都远在 16.7ms 预算内。用户显式设 `LP_NUM_THREADS` 时不覆盖。
- **实测（377 万字 EPUB，960×720，软件渲染）**

  | 场景 | v1.0.1 | v1.0.2 | v1.0.3 |
  |---|---|---|---|
  | 自动阅读·向下滚动 | 592%（60fps 假流畅） | 约 25%（6~10fps，有台阶） | **91.7%（恒定 60fps）** |
  | 帧间隔 | 16.7ms 但实际 270fps | 68~117ms | **16.67ms（60.0fps）** |
  | 自动阅读·按秒翻页 | 592% | 1.9% | **1.9%** |

- 定时翻页逻辑不变：只在翻页那一刻要一帧，中间完全不重绘。

## v1.0.2 更新（打开排版速度 / 自动阅读 CPU）

### 打开书籍：正文 20~30ms 出现，重开几乎瞬时

- **预览安装**：首次打开不再「等整本排完才显示」。时间片排版排到第一屏后立即把已排好的部分
  装进会话，正文马上可见；整本排版在后台按时间片继续，完成后无缝换到全量结果并回到同一阅读位置。
  实测 377 万字 EPUB：**22ms 出正文（70 行）**，1.6s 完成整本分页（旧版要 3.3s 才看到第一屏）。
- **排版结果磁盘缓存**（`<数据目录>/cache/layout/`）：缓存 key = 书籍 id + 宽高 + 全部排版参数
  + 字体 + 正文长度/首尾指纹 + 排版算法版本。同一本书、同一窗口尺寸再次打开直接复用上次的行与
  分页（实测日志 `layout: cache hit`，0ms 完成）。key 任一项变化都不命中，最多保留最近 8 份。
- **时间片调度**：两个时间片之间的等待从 16ms 降到 3ms（旧值让 8ms 的时间片只占 1/3 墙钟时间）；
  首次打开不再白等 160ms 防抖。
- **逐段整形瘦身**：去掉每字符一个 `usize` 的边界表（377 万字 = 30MB 分配搬运），
  无插图占位符时直接借用原文；首行缩进不再把整段按缩进宽度整形两遍。

### 自动阅读：CPU 从「打满多核」降到个位数

- **定时翻页**：旧版固定 60fps 重绘，翻页间隔里画面完全不动也照画。现在只在「该翻页的那一刻」
  请求一帧，实测 **592% → 1.9%** 单核占用。
- **连续滚动**：按「每帧移动 2px」推算帧间隔并夹在 100~167ms（6~10fps），实测
  **592% → 约 26%**。低于 100ms 的间隔反而更贵：实测 33ms 时 eframe 会退化成
  「能画多快画多快」（59fps / 132%），这条下限有回归测试锁住。
- 滚动区域关闭 egui 自带的滚动动画（`animated(false)`）：程序化推进 offset 时不再让 egui
  叠一层动画目标，避免每帧额外重绘；目录/书签跳转因此变成瞬时定位。
- 休眠/挂起恢复后的一次性大间隔不再把正文推走一大段。

### 诊断

- `YOUMENG_PERF=1`（配合 `YOUMENG_LOG_FILE=1`）每 60 帧输出实测帧率 / 帧耗时 / 字形图集占用 /
  阅读模式 / 自动阅读状态，便于复现性能问题；排版相关日志带毫秒级相对时间。

## v1.0.0 主要功能

- 书架：TXT / EPUB / PDF 导入（异步导入 + 进度条）、右键删除书籍
- 阅读：真实字体行粒度分页与虚拟化滚动、EPUB 插图、目录 / 书签 / 搜索
- 阅读设置（Aa）：字号、字距、行距、段距、首行缩进、四边距、配色主题、信息栏等
- 自动阅读：向下滚动（px/s）、按秒翻页；手动操作自动暂停；暂停 3 秒自动隐藏指示条
- 键盘：一个动作可绑定多个键
- 窗口：记住上次窗口大小；窗口缩放不卡顿（时间片渐进重排）
- 托盘：按 xaocen 方式由主窗口托管，默认托盘显示、状态栏（任务栏按钮）隐藏
- 性能：进程优先级「高于正常」、可选显卡加速
- 字体：内置 MiSans Normal + MiSans L3 增量字体；支持从 Aa 设置导入 .ttf / .otf

---

## 1. 工程结构

```
/workspace/audit/youmeng-reader/
├── Cargo.toml                  # [workspace] members = ["crates/core", "crates/app"]
├── .cargo/config.toml          # [resolver] incompatible-rust-versions = "fallback"
├── README.md
├── crates/
│   ├── core/                   # 纯逻辑，不依赖 GUI，可单测
│   │   ├── Cargo.toml          # serde / serde_json / rusqlite(bundled) / sha2 / thiserror
│   │   ├── src/
│   │   │   ├── lib.rs
│   │   │   ├── settings.rs     # ReaderPreferences（45 字段，见 §6 说明）
│   │   │   ├── palette.rs      # ReaderPaletteId + 6 预设浅/深 (text,bg) ARGB
│   │   │   ├── locator.rs      # UTF-16 码元 offset + clamp + surrogate pair 修正
│   │   │   ├── paginate.rs     # 基于 UTF-16 码元计数的分页（带单测）
│   │   │   ├── book.rs         # Book / Collection / TocEntry
│   │   │   └── store.rs        # rusqlite 13 张表 + 最小 CRUD
│   │   └── examples/
│   │       └── mem_probe.rs    # 50 万字符合成书的内存实测
│   └── app/                    # egui 前端
│       ├── Cargo.toml          # eframe 0.29 / egui / rfd / youmeng-core / anyhow
│       └── src/
│           ├── main.rs
│           └── ui/
│               ├── mod.rs          # 应用状态机 + ReaderSession
│               ├── bookshelf.rs    # 书架页 + 导入 TXT（rfd）
│               ├── reader.rs       # 阅读页 + 分页 + ←/→ 翻页
│               ├── settings_panel.rs # Aa 设置面板
│               └── theme.rs        # ARGB<->Color32、主题解析、CJK 字体
└── .github/workflows/build-windows.yml   # windows-2022 原生构建 + MuPDF 探测
```

## 2. crate 职责

### `youmeng-core`（纯逻辑）
| 模块 | 职责 |
| --- | --- |
| `settings` | `ReaderPreferences` 全部字段 + 默认值，serde `#[serde(default)]` 兼容旧 JSON；5 个枚举（对齐/主题/方向/时间/信息槽/常亮）均 `Default`。 |
| `palette` | `ReaderPaletteId`（Custom + 6 预设），`colors()` 返回每套浅/深 (text,bg) ARGB。 |
| `locator` | `Locator { absolute_char_offset }`，UTF-16 **码元**偏移语义；`clamp_to(len)` 数值裁剪；`snap_to_boundary(units)` 修正 surrogate pair。 |
| `paginate` | `paginate(text, chars_per_page) -> Vec<(usize,usize)>`，按 UTF-16 码元切页，绝不劈开 surrogate pair。 |
| `book` | `Book` / `Collection` / `TocEntry` 纯数据模型（可 serde）。 |
| `store` | rusqlite 建 13 张表 + 最小 CRUD（collections / books+documents / progress / preferences / app_settings）。`reader_preferences` 整份 JSON 存一行。 |

### `youmeng-app`（egui 前端）
| 文件 | 职责 |
| --- | --- |
| `ui/mod.rs` | `YoumengApp` 状态机（Shelf/Reader）、`ReaderSession`（持有全文、UTF-16 缓存、分页、页码），`open_book` 与进度写回。 |
| `ui/bookshelf.rs` | 书架列表（标题 + 作者 + 进度%），「导入 TXT」用 `rfd` 选文件 → 读入 → `store.insert_book` → 刷新。 |
| `ui/reader.rs` | 载入全文，按字号/行距/段距/边距估算每页容量并 `paginate`；←/→ 与按钮翻页；「第 x/y 页」；返回书架写回进度。 |
| `ui/settings_panel.rs` | Aa 侧栏：字号/行距/段距/首行缩进/四边距/对齐/主题/配色（含自定义色），改动即时重排。 |
| `ui/theme.rs` | `0xAARRGGBB <-> Color32`，按 `theme_mode + palette + 自定义色` 解析前景/背景；尽力加载系统 CJK 字体。 |

## 3. 如何构建

### Linux / 无头开发机
```bash
rustup default stable          # 本机：rustc 1.100.1 (20ddd0171 2026-11-25)
cd /workspace/audit/youmeng-reader
cargo build                    # 构建 core + app（debug）
cargo test -p youmeng-core      # 运行核心单测
cargo run --example mem_probe -p youmeng-core --release   # 内存实测
```
依赖系统库（egui/glow 链接需要；Debian 13 已验证）：
```bash
apt-get install -y libx11-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libgl1-mesa-dev libegl1-mesa-dev libwayland-dev libxrandr-dev libxi-dev \
  libxcursor-dev libxinerama-dev libfontconfig1-dev libfreetype-dev pkg-config
```
> 本机无 display，`cargo run -p youmeng-app` 会因创建窗口失败报错，属正常；本阶段只要求 `cargo build` 通过。

### windows-2022
```powershell
rustup toolchain install stable-x86_64-pc-windows-msvc
cargo build --release
cargo test -p youmeng-core
# 产物：target\release\youmeng-reader.exe
```
CI 见 `.github/workflows/build-windows.yml`。

## 4. 已实现 vs Todo

### 已实现
- [x] Cargo workspace（core + app），`.cargo/config.toml` resolver fallback
- [x] `ReaderPreferences` 全部字段 + 默认值 + serde（`#[serde(default)]`）
- [x] `ReaderPaletteId` 6 预设浅/深 ARGB（按设计稿色值，单测锁定）
- [x] `Locator` UTF-16 偏移 + clamp + surrogate pair 修正（ASCII/中文/emoji 单测）
- [x] `paginate` 基于 UTF-16 码元分页（不劈开 surrogate pair，单测）
- [x] `Book/Collection/TocEntry` 模型
- [x] rusqlite 13 张表 + 最小 CRUD（preferences 写读相等单测）
- [x] egui MVP：书架列表 / 导入 TXT（rfd）/ 阅读分页 / ←→ 翻页 / 第 x/y 页 / 退出回书架 / 进度写回
- [x] Aa 设置面板：字号、行距、段距、首行缩进、四边距、对齐、主题、配色（含自定义色），实时重排
- [x] mem_probe 内存实测（见 §5）
- [x] windows-2022 CI（含 MuPDF 原生编译探测 job）

### Todo（本阶段明确不做）
- [ ] **EPUB/PDF 渲染**：当前只做 TXT；EPUB 解析（xhtml/css）与 PDF 光栅化未接。
- [ ] **MuPDF 集成**：`mupdf = "0.4"` 仅在 CI 做**编译探测**，未进 app 依赖、未接渲染管线（见 §7）。
- [ ] **完整设置项 UI**：45 字段已全部在结构体/持久化里，但 UI 只接了会触发布局的子集；
      进度信息栏、槽位、背景图/透明度、常亮策略、方向、时间格式等**仅存不接 UI**。
- [ ] **TTS**：已从设计删除，不实现。
- [ ] **托盘 / 系统菜单 / 全局快捷键**：未做。
- [ ] 字体选择、书签/高亮、目录跳转、阅读历史/统计等表已建但未接 UI 流程。

## 5. 内存实测（`cargo run --example mem_probe -p youmeng-core --release`）

50 万字符合成 TXT，`ReaderPreferences::default()`，每页 800 码元。真实输出：

```
=== youmeng-core mem_probe ===
[mem] baseline           VmRSS=    692 KiB (0.68 MiB)  VmHWM=    692 KiB  VmSize=   2804 KiB
[mem] after_generate     VmRSS=    808 KiB (0.79 MiB)  VmHWM=   3496 KiB  VmSize=   2804 KiB
[mem] after_load         VmRSS=   2124 KiB (2.07 MiB)  VmHWM=   3496 KiB  VmSize=   4252 KiB
[mem] after_paginate     VmRSS=   2124 KiB (2.07 MiB)  VmHWM=   3496 KiB  VmSize=   4252 KiB
--- 统计 ---
实际字符数(chars): 500000
UTF-16 码元数    : 500000
UTF-8 字节数     : 1482458
页数             : 625
平均每页码元     : 800.0
VmPeak: 5700 kB   VmSize: 4252 kB   VmHWM: 3496 kB   VmRSS: 2124 kB
```

**结论**：纯核心逻辑（不含 GUI）读入 50 万字符书 + 分页，常驻内存约 **2.07 MiB**，
峰值 RSS **3.4 MiB**。这是后续「极致低内存」的对照基线。注意这是 core 逻辑层数字，
不含 egui/gl/SQLite 页面缓存；接入 GUI 与真实渲染后需在目标设备上重新测。

## 6. 关于「46 字段」

设计稿文字写 **46 个字段**，但逐一枚举的字段清单实际列出 **45 个**。本工程**按清单全部实现这
45 个字段并逐字段对齐默认值**，另有单测 `serialized_field_count_matches_listed_spec`
锁定序列化键数为 45，避免悄然漂移。若确有第 46 个字段，请给出字段名与默认值即可补入
`crates/core/src/settings.rs`。

## 7. MuPDF Windows 原生构建：已知风险与 CI 验证路径

### 本机（Linux）mingw 交叉尝试——失败（真实证据）
在 Linux aarch64 chroot 上用 `x86_64-pc-windows-gnu` 交叉编译 `mupdf = "0.4"`（解析到
`mupdf-sys 0.4.4`）失败，根因是 **mingw 的 GNU `as` 在汇编 MuPDF 内置 harfbuzz 的大对象时
超出 COFF 目标文件节数上限**：

```
/usr/bin/x86_64-w64-mingw32-as: .../thirdparty/harfbuzz/src/hb-subset-plan.o: too many sections (33086)
{standard input}: Fatal error: can't fill 1 byte in section .rdata$_ZStL19piecewise_construct of
  .../thirdparty/harfbuzz/src/hb-subset-plan.o: 'file too big'
/usr/bin/x86_64-w64-mingw32-as: .../thirdparty/harfbuzz/src/hb-subset.o: too many sections (55211)
make: *** [Makethird:86: .../thirdparty/harfbuzz/src/hb-subset-plan.o] Error 1
thread 'main' panicked at .../mupdf-sys-0.4.4/build.rs:259:9:
Build error, exit code 2
```

即：这是 **mingw 交叉工具链的 COFF 节数/对象大小限制**，不是 MuPDF 源码本身的问题；在 Linux
上无法用它可靠产出 Windows 目标。因此**必须在 windows-2022 原生 MSVC（clang/libclang + MSVC
linker）环境验证**，这正是 CI 中独立 `mupdf-probe` job 的用途。

### windows-2022 / MSVC 根因与修复（已定位）
在 `windows-2022` 原生 MSVC 实测：`mupdf-sys 0.4.4` 的 MSVC 构建在 `libresources.vcxproj`
阶段失败（`error MSB3721`，`failed to run custom build command for mupdf-sys`，exit 101）。
根因：该工程用 `bin2coff.exe` 把 `resources\fonts\droid\DroidSansFallback.ttf` 等字体转 obj，
但 crate 发布时通过 `[package.exclude]` 把 `mupdf/resources/fonts/{droid,noto,sil,han}/*` 全部
剔除，导致字体文件缺失 → `Couldn't open file`。MuPDF 及全部 thirdparty 的 C/C++ 本身用
MSVC 编译是通过的，问题只在资源工程引用了不存在的字体。

**修复：升级到 `mupdf 0.8.0`（上游已修复）**。0.8.0 的 `build.rs`/`msbuild.rs` 在 MSVC 下会：
1. `remove_libresources_fonts()`：从 `libresources.vcxproj` 中删除 `fonts\{han,droid,noto,sil}\`
   的所有 bin2coff 引用（仅保留随 crate 发布的 urw base14 字体）；
2. `patch_nan()`：把 `source/fitz/geometry.c` 中的 `NAN` 替换为 `(0.0/0.0)`，规避 VS2022 将
   `NAN` 不再视为编译期常量的问题。
`mupdf-rs` 官方 CI 矩阵已包含 `windows-2022`（每次 push 跑 `cargo test`），可证 0.8.0 在
windows-2022/MSVC 可编译。本仓库 `mupdf-probe` 已改用 `mupdf = "0.8.0"`（`default-features = false`
+ `base14-fonts`，最小化、快速验证）。

### CI 验证路径
`.github/workflows/build-windows.yml`：
1. `mupdf-probe` job（`runs-on: windows-2022`，`continue-on-error: true`）：临时 crate 依赖
   `mupdf = "0.8.0"`，`cargo build --release`，把成败打到日志并上传 `mupdf-build-log` artifact。
   这是「在 windows-2022 上验证 mupdf MSVC 编译」的入口。
2. `build` job：`cargo build --release` 构建 app、`cargo test -p youmeng-core`，
   将 `target/release/youmeng-reader.exe` 复制到 `crates/app/target/release/` 并上传 artifact。

> 本轮运行环境是 chroot、无 GitHub Actions，`workflow` 无法在此触发；文件已按语法写好，作为
> 在 windows-2022 上跑「MuPDF 原生编译」的第一步。

## 8. 其它已知限制
- egui 无原生「两端对齐(two-sided justify)」，`TextAlignment::Justify` 目前仅以占满宽度近似。
- 首次 `cargo build` 会编译 bundled SQLite（`libsqlite3-sys`）与大量 egui 依赖，耗时较长。
- `reader_preferences` 采用整份 JSON 单行存储（简化），未做列级迁移。

---

# 阶段 1：完整阅读核心（TXT 导入 · 章节 · 真实字体分页 · 进度 · 目录 · 书签 · 搜索 · EPUB）

阶段 0 的 20 个单测全部保留、未破坏；阶段 1 新增模块与能力如下。

## 1. 新增模块

| 文件 | 职责 |
|---|---|
| `crates/core/src/import/txt.rs` | TXT 编码检测（BOM/严格 UTF-8/GB18030 候选）→ 解码 → 规范化 → 落盘 `normalized.txt`+`manifest.json` |
| `crates/core/src/import/toc_scan.rs` | TXT 章节扫描（单遍正则，UTF-16 偏移，相邻去重） |
| `crates/core/src/import/epub.rs` | EPUB 导入（zip 解包 → container/OPF → spine 正文 → styleRuns/图片 → nav/NCX 目录） |
| `crates/core/src/search.rs` | 当前书全文子串搜索（UTF-16 偏移 + 片段，ASCII 忽略大小写） |
| `crates/app/src/ui/paging.rs` | 真实字体测量行粒度分页（egui `Galley`） |
| `crates/core/examples/import_probe.rs` | ~10 万字 UTF-8 / GB18030 双样本导入 + 章节扫描探针 |
| `crates/core/examples/epub_probe.rs` | 最小 EPUB 构造并导入的探针 |

依赖新增（`crates/core`）：`encoding_rs 0.8`、`regex 1`、`zip 2`（仅 deflate）、`quick-xml 0.41`。

## 2. TXT 导入全链路

**编码判定顺序**（`detect_and_decode`）：
1. BOM：`EF BB BF`→UTF-8、`FF FE`→UTF-16LE、`FE FF`→UTF-16BE（剥离 BOM 后解码）；
2. 严格 UTF-8：全量 `std::str::from_utf8` 成功即 UTF-8；
3. GB18030 候选：采样前 64 KiB，`encoding_rs::GB18030` 解码，要求「非替换符比例 ≥ 0.98」且「双字节配对比率 ≥ 0.85」；
4. 否则 `Unknown`，**导入直接报错，绝不静默回退系统默认编码**。

**规范化**（`normalize_newlines`）：去开头 BOM(U+FEFF)、`CRLF→LF`、`CR→LF`，**不删除其它字符/空白**。

**产物目录结构**（`data_root = $XDG_DATA_HOME/youmeng-reader` 或 `$HOME/.local/share/youmeng-reader`）：

```
<data_root>/books/
├── local_txt/<contentHash>/          # contentHash = sha256(源字节)
│   ├── normalized.txt                # UTF-8 无 BOM，LF 换行
│   └── manifest.json                 # 见下
└── epub/<contentHash>/
    ├── normalized.txt
    └── manifest.json
```

`manifest.json`（TXT）示例（实测输出）：

```json
{
  "content_hash": "251799f26f899ebbb6a56344a3f0ed6e73b6b75bf6f53a9c5bea8bfd99c52479",
  "normalized_hash": "251799f26f899ebbb6a56344a3f0ed6e73b6b75bf6f53a9c5bea8bfd99c52479",
  "normalized_character_length": 102338,
  "detected_encoding": "utf-8",
  "original_file_name": "probe_utf8.txt",
  "original_byte_length": 304062,
  "normalized_byte_length": 304062,
  "created_at_unix": 1797102951
}
```

> 注意：同一本书的 UTF-8 与 GB18030 版本 `content_hash` 不同（源字节不同，分目录），但 `normalized_hash` 相同（规范化后文本一致），这正确表达了「同内容不同编码」的语义。

## 3. 章节扫描（`scan_chapters`）

- 单遍逐行扫描，按 UTF-16 码元累计行首偏移；
- 锚定行首的正则：`第X章/卷/节/回/部`、`卷X`（X 支持中文数字与阿拉伯数字）、`楔子/序章/序言/前言/后记/尾声/番外/终章`；
- 标题行 ≤ 50 字符，超长视作正文段落，避免「第三章的内容……」误判；
- 相邻去重：行距 ≤ 3 且章号关键字相同者只保留第一处；
- 输出 `Vec<TocEntry{ title, start_char_offset(UTF-16), level }>`，`卷/部→level 0`，其余 `level 1`。

## 4. 真实字体测量分页（`paging::paginate_measured`）

- 用 `ctx.fonts(|f| f.layout_job(job))` 得到 `Galley`，遍历 `galley.rows`（软换行 + 硬换行）；
- 每行按其行高贪心装入「可用高度 = 页高 − 上/下边距」；超出则在**行首另起一页**——页边界永远落在行尾；
- 行区间经「字符索引 → UTF-16 前缀表」映射，**不会劈开 surrogate pair**；
- 章节标题段落首行是**强制分页点**（`chapter_starts`），保证「章节起始是合法分页点」；
- 支持首行缩进（按空格宽度换算）、段间距；页宽考虑左右边距、行高由字号×行高倍数决定；
- 返回连续的 `(start, end)` UTF-16 码元区间，覆盖 `[0, 全文长度]`；
- core 的估算 `paginate` 保留为无 GUI 后备。

## 5. 进度 / 目录 / 书签 / 搜索（app + store）

- **进度持久化**：翻页/返回时把当前页 `absolute_char_offset`(UTF-16) 与百分比写回 `reading_progress`；打开书时读回并 `page_index_for_locator` 恢复到该偏移所在页；
- **目录面板**：阅读页「目录」按钮；点击跳转到章节 `start_char_offset` 所在页；
- **书签**：增/删/跳转，存 `reader_bookmarks`；
- **搜索**：当前书全文子串搜索，返回命中片段与 UTF-16 偏移，点击跳转。

## 6. EPUB 导入（`import_epub_bytes` / `import_epub_file`）

zip 解包 → `META-INF/container.xml` → OPF（metadata/manifest/spine）→ 逐 spine XHTML 用标签剥离抽正文 + `styleRuns(bold/italic/heading)` + 图片引用；各 spine 文本以 `\n\n` 拼接为 normalized text；章节优先取 EPUB3 `nav`，其次 `toc.ncx`（NCX），再回退文档内 `<h1>..<h6>`。产物落盘 `books/epub/<hash>/`。

> 已知边界（见 Todo）：EPUB 的图片只**记录引用**（`resolved_path`），未把图片二进制解包落盘；复杂 CSS/脚注/表格未做精细排版。

## 7. 验收真实输出

```
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.68s

$ cargo test -p youmeng-core
running 43 tests
test result: ok. 43 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ cargo test -p youmeng-app
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ cargo build -p youmeng-app
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.51s
```

`cargo run --example import_probe`（节选）：

```
合成原文字符数      : 102338 chars
===== UTF-8 样本 =====
检测编码            : utf-8
normalized 长度     : 102338 码元 (UTF-16) / 102338 chars / 304062 字节
章节数              : 12
前 3 章：
  - [level 1] 偏移 0       《第一章 初见》
  - [level 1] 偏移 8528    《第二章 风起》
  - [level 1] 偏移 17056   《第三章 夜行》
===== GB18030 样本 =====
检测编码            : gb18030
normalized 长度     : 102338 码元 (UTF-16) / 102338 chars / 304062 字节
章节数              : 12
一致性校验通过：UTF-8 与 GB18030 的 normalized 文本与长度完全一致。
```

`cargo run --example epub_probe`（节选）：

```
书名            : 风起长安
作者            : Some("无名氏")
spine 文档数    : 2
normalized 长度 : 91 码元
章节数          : 2
样式区间数      : 4
图片引用数      : 1
章节：
  - [level 1] 偏移 0      《第一章 入城》
  - [level 1] 偏移 59     《第二章 夜宴》
样式区间（前 6 条）：
  [   0..   6) bold=false italic=false heading=h1
  [  40..  43) bold=true italic=false heading=-
  [  51..  55) bold=false italic=true heading=-
```

`cargo run --example mem_probe -p youmeng-core --release`（节选）：

```
[mem] after_load         VmRSS=   2128 KiB (2.08 MiB)
[mem] after_paginate     VmRSS=   2128 KiB (2.08 MiB)
UTF-16 码元数    : 500000
页数             : 625
VmRSS:    2128 kB
```

> 50 万字符全书加载与分页后 RSS ≈ 2.08 MiB，仍为个位数 MiB。

## 8. 运行方式

```bash
cargo build                       # 编译 workspace
cargo test -p youmeng-core         # core 单测（43）
cargo test -p youmeng-app          # app 分页单测（5，无头 egui）
cargo run --example import_probe -p youmeng-core
cargo run --example epub_probe -p youmeng-core
cargo run --example mem_probe -p youmeng-core --release
# GUI（需显示环境）：
cargo run -p youmeng-app
```

## 9. 已完成 / 未完成(Todo)

**已完成（1~5 核心 + 6~8 尽力项）**
- [x] 1. TXT 导入全链路：BOM/严格 UTF-8/GB18030 检测、规范化、`normalized.txt`+`manifest.json`、`books/local_txt/<hash>/` 落盘；UTF-8 / GB18030 中文样本单测通过。
- [x] 2. TXT 章节扫描 → 目录：`第X章/卷/节/回/部`、`卷X`、特殊章名，UTF-16 偏移，单遍 + 相邻去重；偏移正确性单测通过。
- [x] 3. 真实字体测量行粒度分页：`Galley` 行粒度，行尾断页、不劈 surrogate、章节强制分页点；core 估算分页保留为后备。
- [x] 4. 进度持久化：`reading_progress` 写回 + 重开恢复到偏移所在页 + 「第 x/y 页 · 百分比」。
- [x] 5. 目录面板：打开目录、点击跳转章节起始。
- [x] 6. EPUB 导入（功能最小实现）：container/OPF/spine 正文 + styleRuns(bold/italic/heading) + 图片引用 + nav/NCX 目录，落盘 `books/epub/<hash>/`。
- [x] 7. 书签：增/删/跳转，存 `reader_bookmarks`。
- [x] 8. 全文子串搜索：命中 + 片段 + 跳转。

**Todo（后续阶段）**
- [ ] EPUB 图片二进制解包落盘与显示（当前只记录 `resolved_path` 引用）。
- [ ] EPUB 复杂排版：CSS 样式、脚注、表格、多级 nav 精确到锚点。
- [ ] GUI 端真实渲染与交互回归（本机无显示，仅 `cargo build` 验证；分页以无头 egui 单测覆盖）。
- [ ] `paged_layout_engine` 的 Flutter↔Rust 逐页对拍（需要 Flutter 侧产物）。
- [ ] 大文件流式分页/懒加载（当前全书驻留内存，RSS 已很低但仍在量级上）。

---

# 阶段 2：45 个 ReaderPreferences 设置项全部接 UI · 逐本持久化 · 改后即时生效

把 Flutter 阅读器的 Aa 设置面板与设置页复刻到 Rust+egui：45 个 `ReaderPreferences`
字段**全部接到 egui 原生控件**（Slider / Checkbox / ComboBox / color_edit_button /
SelectableLabel），**每本书一行 JSON 持久化**到 `reader_preferences`，改任意项立即落库并
即时生效（排版类 → 立即 `paginate_measured` 重排且保持当前 offset；外观类 → 立即重绘）。

## 1. 新增 / 变更模块

| 文件 | 变更 |
|---|---|
| `crates/core/src/prefs_ext.rs` | **新增**。app 级设置纯数据 + 序列化：`ReaderCommand`(7) / `InputBindings` / `AutoReadPreferences` / `ReaderViewMode` / `AppSettings`，KV 键常量。 |
| `crates/core/src/settings.rs` | 新增 `ReaderPreferences::sample_all_non_default()`（45 字段全非默认样例）；新增全字段 round-trip、枚举默认值单测。 |
| `crates/core/src/store.rs` | `reader_preferences` 改为 **逐本 `(item_id, json)`**；新增 `save/load_book_preferences`；旧单行表**自动迁移**到 `item_id=0`；新增类型化 KV（`set/get_app_json`、`load/save_app_theme`、`load/save_input_bindings`、`load/save_auto_read`、`load/save_view_mode`）。 |
| `crates/app/src/ui/settings_panel.rs` | **重写**。4 个分类 Tab（排版布局/阅读外观/阅读行为/高级设置），45 字段全部控件 + 「本书阅读模式」+ 字体下拉（扫描 `fonts/`）。 |
| `crates/app/src/ui/reader.rs` | **重写**。滚动/分页双模式、顶/底信息栏（按开关+槽位渲染章节/进度/时钟/电量/全书进度/分隔线）、两端对齐近似、自动阅读驱动、可绑定按键分发、字体应用与回退。 |
| `crates/app/src/ui/theme.rs` | 新增 `apply_app_theme`（app 主题→egui 主题）、`user_font_files`（扫描字体）、`apply_reader_font`（加载用户字体/回退）。 |
| `crates/app/src/ui/app_settings_ui.rs` | **新增**。「设置」页三页：应用主题 / 按键绑定（点击录制改绑）/ AutoRead 速度。 |
| `crates/app/src/ui/autorea.rs` | **新增**。自动阅读计时状态机（分页按秒翻页 / 滚动按速度推进）。 |
| `crates/app/src/ui/mod.rs` | 状态机扩展 `Screen::Settings`；逐本偏好加载/保存；app 主题/按键/autoRead/本书模式接入 KV；排版签名加入字距与对齐。 |
| `crates/app/src/ui/settings_tests.rs` | **新增**。改字号后重排保持 offset、45 字段经 store round-trip、KV 存取三组测试。 |
| `crates/app/examples/settings_probe.rs` | **新增**。45 全非默认偏好存表读回、逐字段断言、打印「45/45 设置项持久化一致」。 |

## 2. 持久化与即时生效

- **逐本**：`ReaderPreferences` 整份 JSON 存 `reader_preferences(item_id, json)`；开书时
  `load_book_preferences`（无记录则回退全局模板 item_id=0 并写入本书）；任何字段改动 →
  下一帧 `persist_prefs()` 逐本落库。旧阶段 1 的单行表在 `Store::open` 时自动迁移到 `item_id=0`
  （`migrates_legacy_single_row_preferences_table` 单测锁定）。
- **应用级 KV（`app_settings`）**：`app.themeMode`（system/light/dark）、
  `reader.inputBindings.windows.v1`（7 命令绑定 JSON）、`reader.autoRead.preferences.v1`
  （速度/间隔 JSON）、`reader.viewMode.<item_id>`（本书滚动/分页）。
- **即时生效**：字号/字距/行距/段距/首行缩进/四边距/对齐 → 改变 `LayoutSig` → 立即
  `paginate_measured` 重排并 `page_index_for_locator(old_offset)` 保持阅读位置；主题/配色/
  自定义色/背景不透明度 → 立即重绘；应用主题 → `ctx.set_theme` 下一帧生效。

## 3. 近似与桌面端限制（明确标注）

- **两端对齐**：egui 无原生 two-sided justify；`TextAlignment::Justify` 以「撑满可用宽度 +
  微增字距/加粗」近似，非逐行拉伸到等宽。
- **字体**：只「列出并尝试加载」`<data>/fonts/*.ttf|otf`；加载失败回退默认并 toast 提示
  （`apply_reader_font` 返回 `Err` 即回退，且清空 `font_id`）。不做字体导入/子集化。
- **背景图**：保存路径并可清除；**图片像素级渲染未实现**（egui 读取/贴图管线未接），
  仍以纯色背景 + 不透明度驱动。遮罩/背景图不透明度已存并可调，效果随图片渲染接入后生效。
- **屏幕方向 / 系统状态栏 / 导航栏 / 挖孔延伸 / 常亮 / 无操作超时**：桌面端**仅存不生效**
  （写库、重启恢复），无 Android 窗口系统交互。
- **时钟**：用 `SystemTime` 的 UTC 时:分（无 tz crate），24h / 12h / 不显示三种格式已生效。
- **电量**：桌面端无电池，信息栏占位显示 `🔋 —`；开关与槽位照常驱动显隐。

## 4. 「设置项接线清单」（45 字段 + 3 项应用设置）

| # | 字段 | 控件 / 行为 | 状态 |
|---|---|---|---|
| 1 | font_id | 字体下拉（系统默认 + 扫描 fonts/）+ 尝试加载/回退 | 已接UI |
| 2 | font_size | 字号滑块 12–32 | 已接UI |
| 3 | letter_spacing | 字距滑块 -0.5–1（步长0.05，参与测量/渲染） | 已接UI |
| 4 | line_height | 行距滑块 1.2–2.4 | 已接UI |
| 5 | paragraph_spacing | 段距滑块 0–32 | 已接UI |
| 6 | first_line_indent | 首行缩进滑块 -2–4 | 已接UI |
| 7 | text_alignment | 左对齐/两端对齐（近似）分段按钮 | 已接UI |
| 8 | padding_top | 上边距滑块 0–48 | 已接UI |
| 9 | padding_bottom | 下边距滑块 0–48 | 已接UI |
| 10 | padding_left | 左边距滑块 0–64 | 已接UI |
| 11 | padding_right | 右边距滑块 0–64 | 已接UI |
| 12 | theme_mode | 跟随系统/浅色/深色（分段） | 已接UI |
| 13 | palette_id | 6 预设按钮 + 自定义 | 已接UI |
| 14 | light_text_color | 自定义浅色正文色（color_edit_button） | 已接UI |
| 15 | light_bg_color | 自定义浅色背景色 | 已接UI |
| 16 | dark_text_color | 自定义深色正文色 | 已接UI |
| 17 | dark_bg_color | 自定义深色背景色 | 已接UI |
| 18 | background_image_path | 文本输入 + 清除 | 已接UI（图片渲染未接） |
| 19 | background_opacity | 背景不透明度滑块 0–1（驱动背景 alpha） | 已接UI |
| 20 | background_image_opacity | 背景图不透明度滑块 0–1（图片渲染未接） | 已接UI（效果待图片） |
| 21 | background_overlay_opacity | 遮罩强度滑块 0–1（遮罩未接） | 已接UI（效果待图片） |
| 22 | show_top_info_bar | 顶部信息栏复选框（驱动渲染） | 已接UI |
| 23 | show_bottom_info_bar | 底部信息栏复选框（驱动渲染） | 已接UI |
| 24 | show_progress_info | 进度信息复选框（页码） | 已接UI |
| 25 | show_system_status_bar | 系统状态栏复选框 | 已接UI（桌面仅存） |
| 26 | hide_navigation_bar | 隐藏导航栏复选框 | 已接UI（桌面仅存） |
| 27 | extend_into_display_cutout | 延伸挖孔复选框 | 已接UI（桌面仅存） |
| 28 | screen_orientation | 方向分段（跟随/自动/竖/横） | 已接UI（桌面仅存） |
| 29 | time_display_mode | 24h/12h/不显示分段（生效） | 已接UI |
| 30 | show_chapter_info | 章节信息复选框（信息栏渲染） | 已接UI |
| 31 | show_chapter_progress_info | 章节进度复选框（信息栏渲染） | 已接UI |
| 32 | show_clock_info | 时钟复选框（信息栏渲染） | 已接UI |
| 33 | show_battery_info | 电量复选框（信息栏占位） | 已接UI |
| 34 | show_whole_book_progress_info | 全书进度复选框 | 已接UI |
| 35 | show_top_info_divider | 顶部信息分隔线复选框 | 已接UI |
| 36 | show_bottom_info_divider | 底部信息分隔线复选框 | 已接UI |
| 37 | show_auto_read_minimal_info | 自动阅读极简信息复选框（生效） | 已接UI |
| 38 | chapter_info_slot | 章节信息槽位下拉（6 槽） | 已接UI |
| 39 | chapter_progress_info_slot | 章节进度槽位下拉 | 已接UI |
| 40 | clock_info_slot | 时钟槽位下拉 | 已接UI |
| 41 | battery_info_slot | 电量槽位下拉 | 已接UI |
| 42 | whole_book_progress_info_slot | 全书进度槽位下拉 | 已接UI |
| 43 | info_divider_slot | 分隔线槽位下拉 | 已接UI |
| 44 | screen_awake_mode | 常亮模式分段（跟随/智能/阅读时） | 已接UI（桌面仅存） |
| 45 | screen_awake_inactivity_minutes | 无操作超时下拉 15/30/60（智能模式启用） | 已接UI（桌面仅存） |
| A | app.themeMode | 设置页「应用主题」分段 → `ctx.set_theme` | 已接UI |
| B | reader.inputBindings.windows.v1 | 设置页「按键绑定」7 命令、点击录制改绑、恢复默认 | 已接UI |
| C | reader.autoRead.preferences.v1 | 设置页「AutoRead」纵向速度 2–100 / 分页间隔 5–120 | 已接UI |

> 说明：45 个字段**全部接 UI**。表中「桌面仅存」「效果待图片」标注的是字段已可改可持久化，
> 只是其物理效果在桌面端无对应系统能力（方向/状态栏/常亮）或图片渲染管线尚未接入
> （背景图/遮罩/背景图不透明度）——这些均在 §3 明确列出，不夸大为“完全生效”。

## 5. 验收真实输出

```
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.04s      # 无 warning

$ cargo build -p youmeng-app
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s      # 通过

$ cargo test -p youmeng-core
running 56 tests
test result: ok. 56 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ cargo test -p youmeng-app
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ cargo run -p youmeng-app --example settings_probe
=== Youmeng Reader settings_probe ===
字段总数: 45
持久化一致: 45/45
45/45 设置项持久化一致
```

合计 **56 + 8 = 64 个测试全绿**（阶段 1 的 48 个全部保留，另新增 16 个：core +13、app +3）。
新增单测覆盖：45 字段 round-trip（`all_45_fields_non_default_roundtrip_is_equal`、
`forty_five_fields_roundtrip_via_store`）、每个枚举默认值（`every_enum_default_value_is_stable`）、
改字号后重排保持 offset（`relayout_after_font_size_change_preserves_offset`）、
KV 存取（`kv_app_theme_roundtrip` / `kv_input_bindings_roundtrip` / `kv_auto_read_roundtrip_and_clamp` /
`app_kv_theme_bindings_autoread_via_store`）、逐本隔离（`per_book_preferences_are_isolated`）、
旧表迁移（`migrates_legacy_single_row_preferences_table`）。

## 6. 阶段 2 仍未接（Todo）
- [ ] 背景图**像素级渲染**（读图 → egui texture → 叠加遮罩），当前只存路径/不透明度。
- [ ] 遮罩层与背景图不透明度的可视化效果（依赖上面图片渲染）。
- [ ] Android 端屏幕方向 / 常亮 / 系统栏的真实系统交互（桌面端只存不生效）。
- [ ] 字体子集化与字体导入流程（当前只列出现有 `.ttf/.otf` 并尝试加载）。
- [ ] 时区化时钟（当前 UTC；无 tz crate）。
- [ ] 「点击录制改绑」目前监听 egui 键盘事件；非焦点窗口的全局热键未接（无全局 hook）。


---

## 阶段 3：MuPDF PDF 渲染正式接入 + EPUB 图片落盘显示

### 3.1 PDF 接入
- **依赖**：`crates/app` 增加 `mupdf = 0.8.0`（`default-features=false`, `features=["base14-fonts","system-fonts"]`），
  特性 `pdf` 且 `default = ["pdf"]`；`--no-default-features` 时完全剔除 mupdf（feature 隔离已本地验证）。
- **渲染后端**：`crates/app/src/pdf.rs` —— `PdfDoc::{open,page_count,page_size,render_page,text_of_page}`；
  `render_page` 用 `Page::to_pixmap(&Matrix::new_scale(scale), &Colorspace::device_rgb(), alpha=false, extras=true)`
  得到 RGBA，`egui::ColorImage::from_rgba_unmultiplied` + `ctx.load_texture` 上传纹理。
- **格式分流**：`youmeng_core::book::BookFormat { Txt, Epub, Pdf }`；`content_items.format` 记录格式，
  `source_path` 记录落盘文件。`store.insert_book_with_format` / `store.insert_pdf_book`。
- **导入**：`import .pdf` 只做「复制源文件到 `books/pdf/<sha256>/source.pdf` + 写 manifest」，
  不进入 `content_documents`；页数惰性读取（打开时由 MuPDF 读）。
- **阅读页**：PDF 分支整页居中显示；`scale = clamp(面板宽/页宽 × 缩放倍率, 0.5, 3.0)`；
  **内存策略**：纹理缓存 key=`(page_index, scale_bits)`，切页/换缩放即 `clear()` 驱逐，只保留当前页一页纹理。
  PDF 单页 612×792 @2x 的 RGBA = 1224×1584×4 = **7,755,264 B ≈ 7.40 MiB**。
- **进度**：复用 `reading_progress.locator` 字段存 **0 基页索引**，`percent = (page+1)/pages*100`。
- **缩放**：工具栏 `－/＋` 与 `Ctrl+滚轮` 调 `pdf_zoom`（0.5–3.0）。

### 3.2 EPUB 图片
- 导入时把 spine 引用的图片二进制写入 `books/epub/<sha256>/images/<N>.<ext>`（按文件头/后缀判扩展名）；
  `EpubImageRef` 增加 `text_offset`（正文里写 `\u{FFFC}` 占位符）与 `storage_path`；`manifest.image_files` 记录清单。
- 阅读页 `render_epub_images`：仅解码当前页范围内的插图（`image` crate → RGBA → egui 纹理），
  按可用宽度缩放；纹理缓存 key=storage_path，切页驱逐；无图/解码失败回退 alt 文本。
- 图片清单以 KV（`book.images.<item_id>`）持久化，打开 EPUB 时载入。

### 3.3 构建 / CI 注意
- MuPDF 的 Windows MSBuild 工程固定 `/MD`（动态 CRT）。因此阶段 3 起 **移除** `.cargo/config.toml` 的
  `+crt-static`，Rust 侧改用动态 CRT，避免与 MuPDF 混用两套 CRT 导致 `LNK2001 __imp_*`；
  CI 打包时把 `vcruntime140(_1)/msvcp140/concrt140` 一并复制进 artifact，做到解压即用。
- CI `build` job 因编译 MuPDF 需更长超时（90 分钟）；测试改用 `cargo test --release` 复用 release 版 MuPDF。
