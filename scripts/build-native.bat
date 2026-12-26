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

if not defined VSROOT (
    echo [ERROR] Visual Studio with MSVC C++ tools not found.
    exit /b 1
)

echo Found Visual Studio at: %VSROOT%
call "%VSROOT%\VC\Auxiliary\Build\vcvars64.bat" >nul
if errorlevel 1 (
    echo [ERROR] Failed to initialize vcvars64.bat
    exit /b 1
)

cd /d "%~dp0\.."
set "ROOT=%CD%"
set "OUT=%ROOT%\native\prebuilt"
set "TMP=%ROOT%\target\native-build"
set "UOBJ=%TMP%\obj"
if not exist "%OUT%" mkdir "%OUT%"
if exist "%UOBJ%" rmdir /s /q "%UOBJ%"
if not exist "%UOBJ%" mkdir "%UOBJ%"
if not exist "%ROOT%\tests\fixtures" mkdir "%ROOT%\tests\fixtures"

set "INC=/I"%ROOT%\native\unlocker-island\src" /I"%ROOT%\native\minhook\include" /I"%ROOT%\native\minhook\src" /I"%ROOT%\native\minhook\src\hde""
set "CFLAGS=/nologo /std:c++20 /EHsc /utf-8 /O2 /MT /D_CRT_SECURE_NO_WARNINGS /DNOMINMAX /c"

echo [1/3] Compiling MinHook...
for %%F in ("%ROOT%\native\minhook\src\buffer.c" "%ROOT%\native\minhook\src\hook.c" "%ROOT%\native\minhook\src\trampoline.c" "%ROOT%\native\minhook\src\hde\hde64.c") do (
    cl %CFLAGS% %INC% "%%F" /Fo"%UOBJ%\mh_%%~nF.obj" || exit /b 1
)

echo [2/3] Compiling UnlockerIsland sources...
for /r "%ROOT%\native\unlocker-island\src\Snap.Hutao.Remastered.UnlockerIsland" %%F in (*.cpp) do (
    set "SUB=%%F"
    set "SUB=!SUB:%ROOT%\native\unlocker-island\src\Snap.Hutao.Remastered.UnlockerIsland\=!"
    set "OBJNAME=!SUB:\=_!"
    set "OBJNAME=!OBJNAME:.cpp=.obj!"
    cl %CFLAGS% %INC% "%%F" /Fo"%UOBJ%\!OBJNAME!" || exit /b 1
)
set "OBJS="
for %%O in ("%UOBJ%\*.obj") do set "OBJS=!OBJS! "%%O""
link /nologo /DLL /OUT:"%OUT%\UnlockerIsland.dll" %OBJS% user32.lib comctl32.lib psapi.lib kernel32.lib advapi32.lib || exit /b 1

echo [3/3] Compiling test fixtures...
cl /nologo /O2 /MT "%ROOT%\native\test_target\child_sleep.c" /Fo"%TMP%\child_sleep.obj" /Fe"%TMP%\child_sleep.exe" /link user32.lib || exit /b 1
copy /Y "%TMP%\child_sleep.exe" "%ROOT%\tests\fixtures\child_sleep.exe" >nul

cl /nologo /O2 /MT /LD "%ROOT%\native\test_target\test_island_mock.c" /Fo"%TMP%\test_island_mock.obj" /Fe"%TMP%\test_island_mock.dll" /link user32.lib /IMPLIB:"%TMP%\test_island_mock.lib" || exit /b 1

cl /nologo /O2 /MT /LD "%ROOT%\native\test_target\mock_plugin.c" /Fo"%TMP%\mock_plugin.obj" /Fe"%TMP%\mock_plugin.dll" /link /IMPLIB:"%TMP%\mock_plugin.lib" || exit /b 1

echo Built UnlockerIsland.dll and test fixtures successfully.
exit /b 0
