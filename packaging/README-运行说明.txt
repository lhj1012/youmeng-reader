Youmeng Reader · 运行说明（Windows x64）
======================================

本包为免安装绿色版。解压后，youmeng-reader.exe 必须与 6 个 DLL 放在同一目录。

一、默认启动（推荐，最稳）
  直接双击 youmeng-reader.exe。
  程序默认走 Mesa llvmpipe 纯 CPU 软件渲染（自动设 GALLIUM_DRIVER=llvmpipe、
  LIBGL_ALWAYS_SOFTWARE=1），不依赖显卡驱动，因此最不容易闪退。
  日志里应出现：
    GL backend: llvmpipe (software, default)
    GL: version=... renderer=llvmpipe (LLVM ..., 64 bits)
  首次用软件渲染会稍慢，属正常。

二、想用显卡加速（D3D12）
  双击 run-hardware.bat（它设 YOUMENG_GL=d3d12 后再启动）。
  这会走系统 / 显卡驱动的 OpenGL（Mesa D3D12 后端），画质与速度最好。
  ⚠ 若闪退：属显卡驱动 / D3D12 后端问题（部分 AMD 卡在首帧呈现阶段会崩），
    回到「直接双击 youmeng-reader.exe」即可，不影响使用。

  也可以手动指定：youmeng-reader.exe --hardware
  或先设环境变量 YOUMENG_GL=d3d12（或 hardware），再启动 exe。

三、run-software-gl.bat 是什么
  与「直接双击 exe」等效，只是再显式设置一次软件渲染变量。
  若你之前把系统环境变量 YOUMENG_GL 设成了 d3d12 想临时回到软件渲染，
  双击它即可（因为程序自身没被 --hardware / YOUMENG_GL 强制，仍走默认软件渲染）。

四、仍然闪退怎么办
  查看与 exe 同目录的 youmeng-reader.log（每次运行都会追加）。
  新版日志会记录：
    - GL backend: llvmpipe (software, default)     本次用的是哪个 GL 后端；
    - frame N update begin / frame N <shelf|reader|settings> drawn / frame N update end
      可看出崩在第几帧、哪个绘制阶段；
    - SEH: code=0x........ addr=0x........
      捕获驱动崩溃 / 访问越界等非 Rust panic 的异常（异常码 + 崩溃地址）。
  把整份 youmeng-reader.log 发回，即可精确定位崩溃点。

五、提示
  - 日志里 "DLL check: 6/6 present" 表示依赖齐全；缺失会写 "WARN: missing xxx"。
  - 书库 / 设置等数据位于 %APPDATA%\YoumengReader。
