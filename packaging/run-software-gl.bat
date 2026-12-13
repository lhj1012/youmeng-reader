@echo off
cd /d "%~dp0"
set GALLIUM_DRIVER=llvmpipe
set LIBGL_ALWAYS_SOFTWARE=1
start "" "youmeng-reader.exe"
