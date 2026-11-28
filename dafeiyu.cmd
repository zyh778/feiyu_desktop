@echo off
rem Windows entry: use the bundled Electron runtime without requiring Node.js.
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0desktop\windows-launch.ps1" %*
exit /b %ERRORLEVEL%
