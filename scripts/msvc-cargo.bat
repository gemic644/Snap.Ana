@echo off
setlocal enabledelayedexpansion
set "VSROOT="
set "PATH=C:\Program Files (x86)\Microsoft Visual Studio\Installer;%PATH%"
for /f "usebackq delims=" %%I in (`vswhere.exe -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2^>nul`) do (
    if not defined VSROOT set "VSROOT=%%I"
)
if not defined VSROOT (
    for %%Y in (2022 18 2026) do (
        for %%E in (Enterprise Community Professional BuildTools Preview Insiders) do (
            if not defined VSROOT (
                if exist "%ProgramFiles%\Microsoft Visual Studio\%%Y\%%E\VC\Auxiliary\Build\vcvars64.bat" (
                    set "VSROOT=%ProgramFiles%\Microsoft Visual Studio\%%Y\%%E"
                )
            )
        )
    )
)
if defined VSROOT (
    call "%VSROOT%\VC\Auxiliary\Build\vcvars64.bat" >nul
) else (
    echo [WARN] vcvars64.bat not found; assuming cl.exe and link.exe are already in PATH.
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
