# Mueve y cambia de tamaño una ventana por su título, para probar que el HUD la sigue.
# uso: powershell -File tools/winmove.ps1 "parte del título" x y ancho alto
param([string]$Title, [int]$X, [int]$Y, [int]$W, [int]$H)
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public static class M {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool r);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[M]::SetProcessDPIAware() | Out-Null
$found = [IntPtr]::Zero
[M]::EnumWindows({ param($h, $l)
  $sb = New-Object Text.StringBuilder 512
  [M]::GetWindowText($h, $sb, 512) | Out-Null
  if ([M]::IsWindowVisible($h) -and $sb.ToString().Contains($Title)) { $script:found = $h; return $false }
  return $true }, [IntPtr]::Zero) | Out-Null
if ($found -eq [IntPtr]::Zero) { Write-Error "No hay ninguna ventana con ese título"; exit 1 }
[M]::MoveWindow($found, $X, $Y, $W, $H, $true) | Out-Null
