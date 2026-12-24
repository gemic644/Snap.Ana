@echo off
setlocal enabledelayedexpansion
chcp 65001 >nul
set "VSWHERE=C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe"
set "VSROOT="
if exist "%VSWHERE%" "%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath > "%TEMP%\vsroot_detect.txt" 2>nul
if exist "%TEMP%\vsroot_detect.txt" set /p VSROOT=<"%TEMP%\vsroot_detect.txt"
del "%TEMP%\vsroot_detect.txt" >nul 2>nul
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
