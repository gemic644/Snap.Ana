@echo off
setlocal enabledelayedexpansion
REM Build UnlockerIsland.dll (MIT, vendored in native/) and the test-mock DLL using MSVC.
chcp 65001 >nul
set "PATH=C:\Program Files (x86)\Microsoft Visual Studio\Installer;%PATH%"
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
    echo [ERROR] Visual Studio MSVC not found.
    exit /b 1
)

cd /d "%~dp0\.."
set "ROOT=%CD%"
set "OUT=%ROOT%\native\prebuilt"
set "TMP=%ROOT%\target\native-build"
if not exist "%OUT%" mkdir "%OUT%"
if not exist "%TMP%\obj" mkdir "%TMP%\obj"

set "INC=/I"%ROOT%\native\unlocker-island\src" /I"%ROOT%\native\minhook\include" /I"%ROOT%\native\minhook\src" /I"%ROOT%\native\minhook\src\hde""
set "CFLAGS=/nologo /std:c++20 /EHsc /utf-8 /O2 /MT /D_CRT_SECURE_NO_WARNINGS /DNOMINMAX /c"

echo [1/3] Compiling MinHook...
for %%F in ("%ROOT%\native\minhook\src\buffer.c" "%ROOT%\native\minhook\src\hook.c" "%ROOT%\native\minhook\src\trampoline.c" "%ROOT%\native\minhook\src\hde\hde64.c") do (
    cl %CFLAGS% %INC% "%%F" /Fo"%TMP%\obj\mh_%%~nF.obj" || exit /b 1
)

echo [2/3] Compiling UnlockerIsland sources...
for /r "%ROOT%\native\unlocker-island\src\Snap.Hutao.Remastered.UnlockerIsland" %%F in (*.cpp) do (
    set "SUB=%%F"
    set "SUB=!SUB:%ROOT%\native\unlocker-island\src\Snap.Hutao.Remastered.UnlockerIsland\=!"
    set "OBJNAME=!SUB:\=_!"
    set "OBJNAME=!OBJNAME:.cpp=.obj!"
    cl %CFLAGS% %INC% "%%F" /Fo"%TMP%\obj\!OBJNAME!" || exit /b 1
)
set "OBJS="
for %%O in ("%TMP%\obj\*.obj") do set "OBJS=!OBJS! "%%O""
link /nologo /DLL /OUT:"%OUT%\UnlockerIsland.dll" %OBJS% user32.lib comctl32.lib psapi.lib kernel32.lib advapi32.lib || exit /b 1

echo [3/3] Compiling test fixtures...
cl /nologo /O2 /MT "%ROOT%\native\test_target\child_sleep.c" /Fo"%TMP%\obj\child_sleep.obj" /Fe"%TMP%\child_sleep.exe" /link user32.lib || exit /b 1
cl /nologo /O2 /MT /LD "%ROOT%\native\test_target\test_island_mock.c" /Fo"%TMP%\obj\mock.obj" /Fe"%TMP%\test_island_mock.dll" /link user32.lib || exit /b 1

echo Built: %OUT%\UnlockerIsland.dll
exit /b 0
