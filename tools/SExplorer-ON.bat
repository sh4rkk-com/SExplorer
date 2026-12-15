@echo off
rem Copies the last build to its own folder and makes Windows open folders and Win+E in it.
rem Changes only your own Windows user. SExplorer-OFF.bat goes back to File Explorer.
set "CARGO_TARGET_DIR=%~dp0..\target"
set "APP=%LOCALAPPDATA%\Programs\SExplorer"
if exist "%~dp0local.bat" call "%~dp0local.bat"
set "SRC=%CARGO_TARGET_DIR%\fast\SExplorer.exe"
if not exist "%SRC%" (
  echo Build not found: %SRC%
  pause
  exit /b 1
)
if not exist "%APP%" mkdir "%APP%"
rem The copy in memory locks the exe it runs from.
"%SRC%" --quit
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Stop-Parked-SExplorer.ps1" "%APP%\SExplorer.exe"
copy /y "%SRC%" "%APP%\SExplorer.exe" >nul || (echo Could not copy. Close SExplorer first. & pause & exit /b 1)
"%APP%\SExplorer.exe" --make-default
echo SExplorer is ON. Press Win+E to try it.
pause
