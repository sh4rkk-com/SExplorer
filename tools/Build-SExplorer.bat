@echo off
rem Rebuilds SExplorer (about 20 s after the first build).
cd /d "%~dp0.."
rem Build output stays outside OneDrive.
set "CARGO_TARGET_DIR=C:\Scripts\SExplorer-target"
rem SExplorer stays in memory after its window closes, which locks the exe. Ask it to quit; if
rem only the hidden copy is left after that, end it. An open window is left alone.
set "EXE=%CARGO_TARGET_DIR%\fast\SExplorer.exe"
if exist "%EXE%" "%EXE%" --quit
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Stop-Parked-SExplorer.ps1" "%EXE%"
if errorlevel 1 (
  echo SExplorer is still open. Close its window, then run this again.
  pause
  exit /b 1
)
"%USERPROFILE%\.cargo\bin\cargo.exe" build --profile fast
pause
