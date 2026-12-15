@echo off
rem Opens the last build.
set "CARGO_TARGET_DIR=%~dp0..\target"
if exist "%~dp0local.bat" call "%~dp0local.bat"
start "" "%CARGO_TARGET_DIR%\fast\SExplorer.exe" %*
