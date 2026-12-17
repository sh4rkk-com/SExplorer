# Ends the SExplorer that runs from $Exe when it only waits in memory (no window on
# screen). Exits with 1 when it still has a window open.
param([Parameter(Mandatory)][string]$Exe)

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class SxWindows {
    delegate bool EnumProc(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextLength(IntPtr window);
    public static bool HasOpenWindow(int process) {
        bool open = false;
        EnumWindows((window, data) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == process && IsWindowVisible(window) && GetWindowTextLength(window) > 0) open = true;
            return !open;
        }, IntPtr.Zero);
        return open;
    }
}
'@

function Get-Running { @(Get-Process SExplorer -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe }) }

for ($i = 0; $i -lt 20 -and (Get-Running).Count; $i++) { Start-Sleep -Milliseconds 100 }
foreach ($process in Get-Running) { if ([SxWindows]::HasOpenWindow($process.Id)) { exit 1 } }
foreach ($process in Get-Running) {
    Stop-Process -Id $process.Id -Force
    $null = $process.WaitForExit(5000)
}
exit 0
