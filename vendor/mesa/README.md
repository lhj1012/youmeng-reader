# Mesa3D 软件 OpenGL（llvmpipe）兜底 DLL

本目录随 Windows 包附带 **Mesa3D 的软件 OpenGL 实现**（llvmpipe，纯 CPU 渲染），
用于在 **没有 GPU 驱动 / 只有 OpenGL 1.1** 的机器（典型场景：RDP 远程桌面、
虚拟机、云主机、精简系统）上让 `youmeng-reader.exe` 正常启动。

背景：`eframe 0.29` 使用 `glow`（OpenGL）后端，要求 OpenGL ≥ 2.0。
在这类机器上系统自带 `opengl32.dll` 只提供 OpenGL 1.1，启动会报：

```
egui_glow: OpenGL: egui_glow requires opengl 2.0+.
```

解决办法：把 Mesa 的 `opengl32.dll` 放到 exe **同目录**。Windows 加载 DLL 时
**优先搜索可执行文件所在目录**（先于 `System32`），因此程序会使用本地的
Mesa `opengl32.dll`，从而获得 **OpenGL 4.x** 的 CPU 软件渲染能力，不再依赖显卡驱动。

## 版本与来源

| 项目 | 值 |
| --- | --- |
| Mesa 版本 | **26.3.1**（2026-11-23 发布） |
| 构建 | `mesa3d-26.3.1-release-mingw.7z`（MinGW 构建，不依赖 VC++ 运行库） |
| 来源 | https://github.com/pal1000/mesa-dist-win/releases/tag/26.3.1 |
| 许可 | Mesa3D 采用 MIT 许可（另含若干第三方组件许可，详见上游 `docs/license.rst`） |

## 文件清单（`vendor/mesa/x64/`）

| 文件 | 大小（字节） | 类型 | 说明 |
| --- | --- | --- | --- |
| `opengl32.dll` | 114,176 | PE32+ x86-64 DLL | WGL 入口 / 加载器，导入 `libgallium_wgl.dll` |
| `libgallium_wgl.dll` | 77,480,448 | PE32+ x86-64 DLL | Gallium WGL 实现，内含 llvmpipe（纯 CPU 软件光栅化） |

说明：
- 这两个文件必须**放在一起**（同在 exe 同目录），因为 `opengl32.dll` 直接导入 `libgallium_wgl.dll`。
- 新版 Mesa 将实现拆分到 `libgallium_wgl.dll`；llvmpipe（CPU）**不需要** `dxil.dll`
  （`dxil.dll` 仅 D3D12 后端需要），因此未附带。
- 这两个 DLL 仅依赖 Windows 系统 DLL（KERNEL32/GDI32/USER32/ole32/ntdll/ADVAPI32/
  VERSION/SHELL32）以及 `api-ms-win-crt-*`（Windows 10/11 已内置于系统的 UCRT），
  无需额外安装 VC++ 运行库或其它 DLL。

## 使用 / 回退

- **默认（无 GPU 驱动 / RDP / 虚拟机）**：保持这些 DLL 与 `youmeng-reader.exe` 同目录即可，
  程序会用 Mesa llvmpipe 软件 OpenGL 启动。
- **正常独立显卡机器**：如果想用硬件 OpenGL（更快），**删除** exe 同目录的
  `opengl32.dll` 与 `libgallium_wgl.dll` 即可，程序会自动改用系统/驱动提供的硬件 OpenGL。
- 如需强制走 CPU 软件渲染，可额外设置环境变量 `GALLIUM_DRIVER=llvmpipe`（一般无需设置）。

## 重新生成

从上游 release 重新获取：

```bash
curl -L -o mesa.7z \
  https://github.com/pal1000/mesa-dist-win/releases/download/26.3.1/mesa3d-26.3.1-release-mingw.7z
7z x -omesa mesa.7z
cp mesa/x64/opengl32.dll mesa/x64/libgallium_wgl.dll vendor/mesa/x64/
```
