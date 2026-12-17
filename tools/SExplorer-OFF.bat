@echo off
rem Back to Windows File Explorer. Undoes SExplorer-ON.bat and leaves the copied app in place.
set "APP=%LOCALAPPDATA%\Programs\SExplorer"
if exist "%~dp0local.bat" call "%~dp0local.bat"
"%APP%\SExplorer.exe" --undo-default
set "SIGNOUT=%errorlevel%"
echo SExplorer is OFF. Windows File Explorer is back.
if "%SIGNOUT%"=="2" echo Win+E opens File Explorer again after you sign out and back in.
pause
