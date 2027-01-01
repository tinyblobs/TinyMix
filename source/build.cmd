@echo off
rem Builds TinyMix.exe and puts it next to START-HERE.txt, or wherever you say: build.cmd other\place.exe
rem Needs only Rust for x86_64-pc-windows-gnu with rust-src: a portable one in a folder called rust
rem next to this app's folder, or else one that is installed.
setlocal
set "app=TinyMix"
set "out=%~f1"
if "%~1"=="" set "out=%~dp0..\%app%.exe"
cd /d "%~dp0"

set "rust=%~dp0..\..\rust"
if exist "%rust%\bin\cargo.exe" set "PATH=%rust%\bin;%PATH%"
if exist "%rust%\bin\cargo.exe" set "CARGO_HOME=%rust%\home"
set RUSTC_BOOTSTRAP=1
rem Rust's own linker, called directly. It reads the DLLs of Windows, so no other libraries are needed.
set CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=rust-lld
for /f "delims=" %%i in ('rustc --print sysroot') do set "libs=%%i\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
set RUSTFLAGS=-C linker-flavor=ld.lld -C link-self-contained=no -C link-arg=-L%libs% -C link-arg=-L%SystemRoot%\System32 -C link-arg=-e -C link-arg=start -C link-arg=--subsystem=windows:6.0 -C link-arg=--no-insert-timestamp -C link-arg=-Xlink=/merge:.pdata=.rdata -C llvm-args=-inline-threshold=50
set "CARGO_TARGET_DIR=%~dp0target"

cargo build --release --locked --target x86_64-pc-windows-gnu
if errorlevel 1 goto failed
copy /y "target\x86_64-pc-windows-gnu\release\%app%.exe" "%out%" >nul
if errorlevel 1 goto inuse
rmdir /s /q target
echo Done: %out%
if "%~1"=="" pause
exit /b 0

:inuse
echo Couldn't replace %out%
echo If %app% is still running, right-click him by the clock, pick Exit, and run this again.
:failed
if "%~1"=="" pause
exit /b 1
