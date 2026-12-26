@echo off
setlocal
cd /d "%~dp0"

if not exist src-tauri\vendor\ffmpeg\bin\ffmpeg.exe (
    echo ffmpeg is missing from src-tauri\vendor\ffmpeg, see README.md
    goto failed
)

if exist bin\sawthat.exe (
    2>nul (call ) >>bin\sawthat.exe || goto locked
)

if not exist node_modules (
    call npm install || goto failed
)

set setup=src-tauri\target\release\bundle\nsis
if exist %setup% rmdir /s /q %setup%

set key=%USERPROFILE%\.tauri\sawthat.key
set release=
if exist "%key%" (
    set "TAURI_SIGNING_PRIVATE_KEY=%key%"
    set release=--config src-tauri\release.conf.json
)
call npx tauri build --ci %release% || goto failed

if not exist bin\installer mkdir bin\installer
copy /y src-tauri\target\release\sawthat.exe bin\ >nul || goto locked
copy /y src-tauri\vendor\ffmpeg\bin\* bin\ >nul || goto locked
copy /y src-tauri\vendor\ffmpeg\LICENSE.txt bin\ffmpeg-license.txt >nul || goto locked
del /q bin\installer\*-setup.exe bin\installer\latest.json 2>nul
copy /y %setup%\*-setup.exe bin\installer\ >nul || goto locked
if defined release (
    node scripts\manifest.js %setup% bin\installer || goto failed
)

echo.
echo app:       %~dp0bin\sawthat.exe
echo installer: %~dp0bin\installer
if not defined release echo no signing key was found, so this build cannot be used as an update
pause
exit /b 0

:locked
echo.
echo could not write to bin, quit sawthat from the tray and try again

:failed
echo.
echo build failed
pause
exit /b 1
