@echo off
rem Builds the Tauri Android app on this machine. Sets the same EWDK
rem INCLUDE/PATH fix as build-desktop.cmd (host build scripts like
rem vswhom-sys compile C++ with cl.exe), plus JDK 17 / Android SDK / NDK.
rem Usage: scripts\build-android.cmd build --debug --apk --target aarch64
call D:\Softwares\Rust\rust-env.cmd
set "PATH=%EW%\Windows Kits\10\bin\10.0.28000.0\x64;%PATH%"
set "INCLUDE=%MSVC%\include;%EW%\Windows Kits\10\Include\10.0.28000.0\um;%EW%\Windows Kits\10\Include\10.0.28000.0\ucrt;%EW%\Windows Kits\10\Include\10.0.28000.0\shared;%EW%\Windows Kits\10\Include\10.0.28000.0\winrt;%EW%\Windows Kits\10\Include\10.0.28000.0\cppwinrt"
set "JAVA_HOME=C:\Program Files\Eclipse Adoptium\jdk-17.0.17.10-hotspot"
set "ANDROID_HOME=D:\Softwares\Android"
set "NDK_HOME=D:\Softwares\Android\ndk\27.1.12297006"
npx -y @tauri-apps/cli@^2 android %*
