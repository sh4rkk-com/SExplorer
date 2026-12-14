@echo off
rem SExplorer switch: ON
rem Copies the latest build to C:\Scripts\SExplorer-app and makes Windows open folders in it.
rem Changes only your own user keys (HKCU), including a sign-in entry that starts it hidden. Run SExplorer-OFF.bat to go back to File Explorer.

set "SRC=C:\Scripts\SExplorer-target\fast\SExplorer.exe"
set "APP=C:\Scripts\SExplorer-app"
set "EXE=%APP%\SExplorer.exe"

if not exist "%SRC%" (
  echo Build not found: %SRC%
  pause
  exit /b 1
)
if not exist "%APP%" mkdir "%APP%"
rem SExplorer stays in memory after its window closes; stop that copy so the exe can be replaced.
powershell -NoProfile -Command "Get-Process SExplorer -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq 'C:\Scripts\SExplorer-app\SExplorer.exe' } | Stop-Process -Force"
timeout /t 1 /nobreak >nul
copy /y "%SRC%" "%EXE%" >nul || (echo Could not copy. Close SExplorer first. & pause & exit /b 1)

rem Win+E and "This PC" shortcuts
reg add "HKCU\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" /ve /d "\"%EXE%\"" /f >nul
reg add "HKCU\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" /v DelegateExecute /d "" /f >nul

rem Folders and drives opened from the desktop, other apps and Run
reg add "HKCU\Software\Classes\Directory\shell" /ve /d "sexplorer" /f >nul
reg add "HKCU\Software\Classes\Directory\shell\sexplorer" /ve /d "Open in SExplorer" /f >nul
reg add "HKCU\Software\Classes\Directory\shell\sexplorer\command" /ve /d "\"%EXE%\" \"%%1\"" /f >nul
reg add "HKCU\Software\Classes\Drive\shell" /ve /d "sexplorer" /f >nul
reg add "HKCU\Software\Classes\Drive\shell\sexplorer" /ve /d "Open in SExplorer" /f >nul
reg add "HKCU\Software\Classes\Drive\shell\sexplorer\command" /ve /d "\"%EXE%\" \"%%1\"" /f >nul

rem Start it hidden at sign-in, so the first window of the day opens instantly too
reg add "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v SExplorer /d "\"%EXE%\" --background" /f >nul
start "" "%EXE%" --background

echo SExplorer is ON. Press Win+E to try it.
pause
