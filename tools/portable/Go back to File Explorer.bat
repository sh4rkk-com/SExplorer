@echo off
rem Undoes "Make SExplorer my default.bat": folders, drives and Win+E open in Windows
rem File Explorer again. No admin rights needed.
"%~dp0SExplorer.exe" --undo-default
set "SIGNOUT=%errorlevel%"
echo Done. Windows File Explorer is back.
if "%SIGNOUT%"=="2" echo Win+E opens File Explorer again after you sign out and back in.
echo.
pause
