@echo off
setlocal
title Vault - Windows build
cd /d "%~dp0app\src-tauri"
set "CARGO=%USERPROFILE%\.cargo\bin\cargo.exe"
if not exist "%CARGO%" (
  echo Rust was not found. Install Rust and the Tauri CLI first, see README.md.
  pause
  exit /b 1
)
echo Building Vault for Windows. The first build takes 10-20 minutes.
echo A log is saved to build-log.txt next to this file.
echo.
if exist "target\release\bundle\nsis" del /f /q "target\release\bundle\nsis\*.exe" >nul 2>&1

"%CARGO%" tauri build --bundles nsis > "%~dp0build-log.txt" 2>&1
if not errorlevel 1 goto built

rem "Access is denied" at the last step usually means Windows or antivirus is still
rem scanning the new installer. Wait and try again: the app is already compiled, so it's quick.
findstr /c:"Access is denied" "%~dp0build-log.txt" >nul
if errorlevel 1 goto failed
echo Windows or your antivirus was holding a file. Trying again in 15 seconds...
timeout /t 15 /nobreak >nul
"%CARGO%" tauri build --bundles nsis > "%~dp0build-log.txt" 2>&1
if not errorlevel 1 goto built

:failed
echo.
echo The build failed. The details are in build-log.txt.
pause
exit /b 1

:built
if not exist "%~dp0builds" mkdir "%~dp0builds"
for %%F in ("target\release\bundle\nsis\*.exe") do (
  set "N=%%~nxF"
  call copy /y "%%F" "%~dp0builds\%%N: =-%%" >nul
)
echo.
echo Done. The installer is in the "builds" folder.
explorer "%~dp0builds"
pause
