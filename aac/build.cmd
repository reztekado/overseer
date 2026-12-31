@echo off
rem SPDX-License-Identifier: MIT
rem
rem Compiles the AAC library for overseer on Windows, and puts it in the folder
rem above this one, or in the folder that you give. Read README.md first.
setlocal
set "folder=%~dp0.."
if not "%~1"=="" set "folder=%~f1"
set "name=overseer-aac-windows-x64.dll"
rem This Rust version brings its own linker. Visual Studio is not necessary.
set "rust=stable-x86_64-pc-windows-gnu"
cd /d "%~dp0" || exit /b 1

where rustup >nul 2>nul
if errorlevel 1 (
    echo Rust is not installed. Install rustup from https://rustup.rs 1>&2
    exit /b 1
)

echo This downloads and compiles the Fraunhofer FDK AAC Codec Library for Android.
echo Its license is in the file NOTICE. It gives no patent license.

rustup toolchain install %rust% --profile minimal --no-self-update || exit /b 1
cargo +%rust% build --release --locked --target-dir target || exit /b 1
copy /y "target\release\overseer_aac.dll" "%folder%\%name%" >nul || exit /b 1
echo The library is ready: %folder%\%name%
