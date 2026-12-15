@echo off
rem Rebuilds SExplorer (about 20 s after the first build).
cd /d "%~dp0.."
rem Build output stays outside OneDrive.
set "CARGO_TARGET_DIR=C:\Scripts\SExplorer-target"
rem SExplorer stays in memory after its window closes; end it so the exe can be replaced.
if exist "%CARGO_TARGET_DIR%\fast\SExplorer.exe" "%CARGO_TARGET_DIR%\fast\SExplorer.exe" --quit
timeout /t 1 /nobreak >nul
"%USERPROFILE%\.cargo\bin\cargo.exe" build --profile fast
pause
