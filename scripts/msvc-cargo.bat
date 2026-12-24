@echo off
REM Build / check this project with the MSVC toolchain (CPUI + bundled SQLite).
REM Usage: scripts\msvc-cargo.bat cargo check
setlocal
set "PATH=C:\Program Files (x86)\Microsoft Visual Studio\Installer;%PATH%"
chcp 65001 >nul

set "VSROOT="
for %%P in (
    "%ProgramFiles%\Microsoft Visual Studio\2022\Community"
    "%ProgramFiles%\Microsoft Visual Studio\2022\BuildTools"
    "%ProgramFiles%\Microsoft Visual Studio\18\Community"
    "%ProgramFiles%\Microsoft Visual Studio\18\BuildTools"
    "%ProgramFiles%\Microsoft Visual Studio\18\Insiders"
) do (
    if not defined VSROOT (
        if exist "%%~P\VC\Auxiliary\Build\vcvars64.bat" set "VSROOT=%%~P"
    )
)

if defined VSROOT (
    call "%VSROOT%\VC\Auxiliary\Build\vcvars64.bat" >nul
) else (
    echo [WARN] vcvars64.bat not found; assuming cl.exe and link.exe are in PATH.
)

set "CARGO_BIN=%USERPROFILE%\.rustup\toolchains\1.100.1-x86_64-pc-windows-msvc\bin"
if exist "%CARGO_BIN%\cargo.exe" (
    set "CARGO_CMD=%CARGO_BIN%\cargo.exe"
) else (
    set "CARGO_CMD=cargo"
)

cd /d "%~dp0\.."
if /i "%1"=="cargo" shift
"%CARGO_CMD%" %*
exit /b %ERRORLEVEL%
