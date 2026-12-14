@echo off
rem Rebuilds SExplorer (about 20 s after the first build). Close SExplorer first.
cd /d "%~dp0.."
rem Build output stays outside OneDrive.
set "CARGO_TARGET_DIR=C:\Scripts\SExplorer-target"
"%USERPROFILE%\.cargo\bin\cargo.exe" build --profile fast
pause
