# Captures one window (by process id or title) to a PNG, without showing the rest of the desktop.
# Usage:
#   powershell -File capture-window.ps1 -ProcessId 1234 -Out shot.png [-Crop "x,y,w,h"] [-Scale 0.5]
#   powershell -File capture-window.ps1 -TitleLike "*SExplorer-testdata*" -Out shot.png
# Also prints the window rectangle, so other scripts can place or compare windows.
param(
    [int]$ProcessId = 0,
    [string]$TitleLike = "",
    [string]$ClassName = "",
    [Parameter(Mandatory = $true)][string]$Out,
    [string]$Crop = "",
    [double]$Scale = 1.0
)

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class CapWin {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int size);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
"@

$found = $null
$cb = [CapWin+EnumProc]{
    param($h, $l)
    if (-not [CapWin]::IsWindowVisible($h)) { return $true }
    $sb = New-Object System.Text.StringBuilder 512
    [void][CapWin]::GetWindowText($h, $sb, 512)
    $cls = New-Object System.Text.StringBuilder 256
    [void][CapWin]::GetClassName($h, $cls, 256)
    [uint32]$wpid = 0
    [void][CapWin]::GetWindowThreadProcessId($h, [ref]$wpid)
    $ok = $true
    if ($ProcessId -ne 0 -and $wpid -ne $ProcessId) { $ok = $false }
    if ($TitleLike -ne "" -and -not ($sb.ToString() -like $TitleLike)) { $ok = $false }
    if ($ClassName -ne "" -and $cls.ToString() -ne $ClassName) { $ok = $false }
    if ($ok -and $sb.Length -gt 0) { $script:found = $h; return $false }
    return $true
}
[void][CapWin]::EnumWindows($cb, [IntPtr]::Zero)
if (-not $found) { Write-Error "window not found"; exit 1 }

# DWMWA_EXTENDED_FRAME_BOUNDS (9) gives the visible frame without the invisible resize border.
$r = New-Object CapWin+RECT
[void][CapWin]::GetWindowRect($found, [ref]$r)
$f = New-Object CapWin+RECT
[void][CapWin]::DwmGetWindowAttribute($found, 9, [ref]$f, 16)
$w = $r.R - $r.L; $h = $r.B - $r.T
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
[void][CapWin]::PrintWindow($found, $hdc, 2)   # PW_RENDERFULLCONTENT
$g.ReleaseHdc($hdc); $g.Dispose()

# Trim the invisible border so both apps compare frame to frame.
$ox = $f.L - $r.L; $oy = $f.T - $r.T
$fw = $f.R - $f.L; $fh = $f.B - $f.T
if ($fw -gt 0 -and $fh -gt 0 -and ($ox -gt 0 -or $oy -gt 0 -or $fw -lt $w)) {
    $bmp = $bmp.Clone((New-Object System.Drawing.Rectangle $ox, $oy, $fw, $fh), $bmp.PixelFormat)
}
if ($Crop -ne "") {
    $c = $Crop.Split(",") | ForEach-Object { [int]$_ }
    $bmp = $bmp.Clone((New-Object System.Drawing.Rectangle $c[0], $c[1], $c[2], $c[3]), $bmp.PixelFormat)
}
if ($Scale -ne 1.0) {
    $nw = [int]($bmp.Width * $Scale); $nh = [int]($bmp.Height * $Scale)
    $s = New-Object System.Drawing.Bitmap $nw, $nh
    $g2 = [System.Drawing.Graphics]::FromImage($s)
    $g2.InterpolationMode = "HighQualityBicubic"
    $g2.DrawImage($bmp, 0, 0, $nw, $nh); $g2.Dispose()
    $bmp = $s
}
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
"hwnd=$found frame=$($f.L),$($f.T),$fw,$fh saved=$Out size=$($bmp.Width)x$($bmp.Height)"
