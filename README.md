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
2. `build` job：`cargo build --release` 构建 app、`cargo test -p xaocen-core`，
   将 `target/release/xaocen-rs.exe` 复制到 `crates/app/target/release/` 并上传 artifact。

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

**产物目录结构**（`data_root = $XDG_DATA_HOME/xaocen-rs` 或 `$HOME/.local/share/xaocen-rs`）：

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

$ cargo test -p xaocen-core
running 43 tests
test result: ok. 43 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ cargo test -p xaocen-app
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ cargo build -p xaocen-app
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

`cargo run --example mem_probe -p xaocen-core --release`（节选）：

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
cargo test -p xaocen-core         # core 单测（43）
cargo test -p xaocen-app          # app 分页单测（5，无头 egui）
cargo run --example import_probe -p xaocen-core
cargo run --example epub_probe -p xaocen-core
cargo run --example mem_probe -p xaocen-core --release
# GUI（需显示环境）：
cargo run -p xaocen-app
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
