Youmeng Reader · 运行说明（Windows x64）
======================================

本包为免安装绿色版。解压后，youmeng-reader.exe 必须与 6 个 DLL 放在同一目录。

一、默认启动
  双击 youmeng-reader.exe（或 run-hardware.bat）。
  走系统 / 显卡驱动的 OpenGL（Mesa D3D12 后端），画质最好。

二、如果闪退（窗口一闪而过 / 首帧渲染后立刻消失）
  改用 run-software-gl.bat。
  它会强制 Mesa llvmpipe 纯 CPU 软件渲染（GALLIUM_DRIVER=llvmpipe、
  LIBGL_ALWAYS_SOFTWARE=1），绕开部分 AMD 驱动上会崩溃的 D3D12 后端。
  首次用软件渲染会稍慢，属正常。

三、仍然闪退怎么办
  查看与 exe 同目录的 youmeng-reader.log（每次运行都会追加）。
  新版日志会记录：
    - frame N update begin / frame N <shelf|reader|settings> drawn / frame N update end
      可看出崩在第几帧、哪个绘制阶段；
    - SEH: code=0x........ addr=0x........
      捕获驱动崩溃 / 访问越界等非 Rust panic 的异常（异常码 + 崩溃地址）。
  把整份 youmeng-reader.log 发回，即可精确定位崩溃点。

四、提示
  - 日志里 "DLL check: 6/6 present" 表示依赖齐全；缺失会写 "WARN: missing xxx"。
  - 书库 / 设置等数据位于 %APPDATA%\YoumengReader。
