@echo off
rem Undoes "Make SExplorer my default.bat": folders, drives and Win+E open in Windows
rem File Explorer again. No admin rights needed.
"%~dp0SExplorer.exe" --undo-default
echo Done. Windows File Explorer is back.
echo.
pause
