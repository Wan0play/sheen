@echo off
rem Removes WinRust with the script beside this file, then Sheen takes over. Double-click it, not as administrator.
set "PS=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
if defined PROCESSOR_ARCHITEW6432 set "PS=%SystemRoot%\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
"%PS%" -NoProfile -ExecutionPolicy Bypass -File "%~dp0remove-winrust.ps1"
if errorlevel 1 pause
