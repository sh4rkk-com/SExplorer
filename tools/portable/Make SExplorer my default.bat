@echo off
rem Folders, drives and Win+E open in SExplorer from now on. No admin rights needed:
rem this changes only your own Windows user, and the other .bat file undoes it.
"%~dp0SExplorer.exe" --make-default
if errorlevel 1 (
  echo Something went wrong. Nothing else was changed.
) else (
  echo Done. Press Win+E to try it.
  echo.
  echo Keep this folder where it is. Before you move or delete it, run
  echo "Go back to File Explorer.bat" first.
)
echo.
pause
