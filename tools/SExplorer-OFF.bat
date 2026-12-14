@echo off
rem SExplorer switch: OFF (back to Windows File Explorer, e.g. for screen recordings)
rem Removes only the keys SExplorer-ON.bat added. Leaves C:\Scripts\SExplorer-app in place.

reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v SExplorer /f >nul 2>&1
powershell -NoProfile -Command "Get-Process SExplorer -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq 'C:\Scripts\SExplorer-app\SExplorer.exe' } | Stop-Process -Force"
reg delete "HKCU\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}" /f >nul 2>&1
reg delete "HKCU\Software\Classes\Directory\shell\sexplorer" /f >nul 2>&1
reg delete "HKCU\Software\Classes\Directory\shell" /ve /f >nul 2>&1
reg delete "HKCU\Software\Classes\Drive\shell\sexplorer" /f >nul 2>&1
reg delete "HKCU\Software\Classes\Drive\shell" /ve /f >nul 2>&1

echo SExplorer is OFF. Windows File Explorer is back.
pause
