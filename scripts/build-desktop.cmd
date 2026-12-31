@echo off
rem Builds the Tauri desktop app. rust-env.cmd sets PATH/LIB for the EWDK
rem linker but not INCLUDE, which the WebView2 C++ shim needs — set it here
rem from the same EWDK install (MSVC + Windows SDK include dirs).
call D:\Softwares\Rust\rust-env.cmd
set "PATH=%EW%\Windows Kits\10\bin\10.0.28000.0\x64;%PATH%"
set "INCLUDE=%MSVC%\include;%EW%\Windows Kits\10\Include\10.0.28000.0\um;%EW%\Windows Kits\10\Include\10.0.28000.0\ucrt;%EW%\Windows Kits\10\Include\10.0.28000.0\shared;%EW%\Windows Kits\10\Include\10.0.28000.0\winrt;%EW%\Windows Kits\10\Include\10.0.28000.0\cppwinrt"
cargo %*
