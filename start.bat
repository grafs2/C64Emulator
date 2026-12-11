@echo off
rem C64 emulator: choose a cartridge (CartridgeGames\*.crt) or disk (Disks\) and start it
setlocal
cd /d "%~dp0"

rem Rebuild after code changes (only takes longer the first time)
cargo build --release --quiet
if not exist target\release\c64emu.exe (
    echo Could not build the emulator. Is Rust installed? See README.md.
    pause
    exit /b 1
)

:menu
cls
echo ===== C64 Emulator =====
echo.
set count=0
for %%f in (CartridgeGames\*.crt) do call :add "%%f" ""
rem Disks: one folder per game (with all of its disks) or single images
if exist Disks for /d %%d in (Disks\*) do call :add "%%d" "  [Disk]"
if exist Disks for %%f in (Disks\*.d64 Disks\*.g64) do call :add "%%f" "  [Disk]"
if %count%==0 echo   (no games found in CartridgeGames or Disks)
echo.
echo   0) No game (BASIC)
echo   Q) Quit (or just press Enter)
echo.
set "choice="
set /p "choice=Your choice: "
if not defined choice exit /b 0
if /i "%choice%"=="q" exit /b 0
if "%choice%"=="0" (
    target\release\c64emu.exe
    goto done
)

set "file="
call set "file=%%game_%choice%%%"
if not defined file goto menu
target\release\c64emu.exe "%file%"

:done
rem Keep error messages visible (e.g. unsupported cartridge type)
if errorlevel 1 pause
goto menu

:add
set /a count+=1
set "game_%count%=%~1"
echo   %count%) %~n1%~2
goto :eof
