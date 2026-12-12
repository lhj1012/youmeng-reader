# XAOCEN Reader · Rust 重写工程地基（MVP 垂直切片）

把 Flutter 阅读器重写成 Rust 的**工程骨架 + 可运行垂直切片**。当前阶段目标不是完整阅读器，
而是先把「纯逻辑核心（core）+ egui 前端（app）」的骨架、数据模型、持久化、分页语义和
Windows 原生构建入口立起来，作为后续逐步替换的工程地基。

- 纯核心逻辑 `xaocen-core` 与 GUI 完全解耦，可单测、可无头运行；
- 前端 `xaocen-app` 用 egui/eframe 0.29，跑通「书架 → 导入 TXT → 阅读 → Aa 设置实时重排」；
- 提供一份 `windows-2022` 原生 CI，用来验证 MuPDF 能否在 MSVC 下编译（下一步接入 PDF）。

---

## 1. 工程结构

```
/workspace/audit/xaocen-rs/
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
│       ├── Cargo.toml          # eframe 0.29 / egui / rfd / xaocen-core / anyhow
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

### `xaocen-core`（纯逻辑）
| 模块 | 职责 |
| --- | --- |
| `settings` | `ReaderPreferences` 全部字段 + 默认值，serde `#[serde(default)]` 兼容旧 JSON；5 个枚举（对齐/主题/方向/时间/信息槽/常亮）均 `Default`。 |
| `palette` | `ReaderPaletteId`（Custom + 6 预设），`colors()` 返回每套浅/深 (text,bg) ARGB。 |
| `locator` | `Locator { absolute_char_offset }`，UTF-16 **码元**偏移语义；`clamp_to(len)` 数值裁剪；`snap_to_boundary(units)` 修正 surrogate pair。 |
| `paginate` | `paginate(text, chars_per_page) -> Vec<(usize,usize)>`，按 UTF-16 码元切页，绝不劈开 surrogate pair。 |
| `book` | `Book` / `Collection` / `TocEntry` 纯数据模型（可 serde）。 |
| `store` | rusqlite 建 13 张表 + 最小 CRUD（collections / books+documents / progress / preferences / app_settings）。`reader_preferences` 整份 JSON 存一行。 |

### `xaocen-app`（egui 前端）
| 文件 | 职责 |
| --- | --- |
| `ui/mod.rs` | `XaocenApp` 状态机（Shelf/Reader）、`ReaderSession`（持有全文、UTF-16 缓存、分页、页码），`open_book` 与进度写回。 |
| `ui/bookshelf.rs` | 书架列表（标题 + 作者 + 进度%），「导入 TXT」用 `rfd` 选文件 → 读入 → `store.insert_book` → 刷新。 |
| `ui/reader.rs` | 载入全文，按字号/行距/段距/边距估算每页容量并 `paginate`；←/→ 与按钮翻页；「第 x/y 页」；返回书架写回进度。 |
| `ui/settings_panel.rs` | Aa 侧栏：字号/行距/段距/首行缩进/四边距/对齐/主题/配色（含自定义色），改动即时重排。 |
| `ui/theme.rs` | `0xAARRGGBB <-> Color32`，按 `theme_mode + palette + 自定义色` 解析前景/背景；尽力加载系统 CJK 字体。 |

## 3. 如何构建

### Linux / 无头开发机
```bash
rustup default stable          # 本机：rustc 1.100.1 (20ddd0171 2026-11-25)
cd /workspace/audit/xaocen-rs
cargo build                    # 构建 core + app（debug）
cargo test -p xaocen-core      # 运行核心单测
cargo run --example mem_probe -p xaocen-core --release   # 内存实测
```
依赖系统库（egui/glow 链接需要；Debian 13 已验证）：
```bash
apt-get install -y libx11-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libgl1-mesa-dev libegl1-mesa-dev libwayland-dev libxrandr-dev libxi-dev \
  libxcursor-dev libxinerama-dev libfontconfig1-dev libfreetype-dev pkg-config
```
> 本机无 display，`cargo run -p xaocen-app` 会因创建窗口失败报错，属正常；本阶段只要求 `cargo build` 通过。

### windows-2022
```powershell
rustup toolchain install stable-x86_64-pc-windows-msvc
cargo build --release
cargo test -p xaocen-core
# 产物：target\release\xaocen-rs.exe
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

## 5. 内存实测（`cargo run --example mem_probe -p xaocen-core --release`）

50 万字符合成 TXT，`ReaderPreferences::default()`，每页 800 码元。真实输出：

```
=== xaocen-core mem_probe ===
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

### CI 验证路径
`.github/workflows/build-windows.yml`：
1. `mupdf-probe` job（`runs-on: windows-2022`，`continue-on-error: true`）：临时 crate 依赖
   `mupdf = "0.4"`，`cargo build --release`，把成败打到日志并上传 `mupdf-build-log` artifact。
   这是「下一步在 windows-2022 上验证 mupdf MSVC 编译」的入口。
2. `build` job：`cargo build --release` 构建 app、`cargo test -p xaocen-core`，
   将 `target/release/xaocen-rs.exe` 复制到 `crates/app/target/release/` 并上传 artifact。

> 本轮运行环境是 chroot、无 GitHub Actions，`workflow` 无法在此触发；文件已按语法写好，作为
> 在 windows-2022 上跑「MuPDF 原生编译」的第一步。

## 8. 其它已知限制
- egui 无原生「两端对齐(two-sided justify)」，`TextAlignment::Justify` 目前仅以占满宽度近似。
- 首次 `cargo build` 会编译 bundled SQLite（`libsqlite3-sys`）与大量 egui 依赖，耗时较长。
- `reader_preferences` 采用整份 JSON 单行存储（简化），未做列级迁移。
