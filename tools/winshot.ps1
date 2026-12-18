# Foto de una ventana por su título (aunque esté tapada), con PrintWindow.
# uso: powershell -File tools/winshot.ps1 "parte del título" foto.png
# Con -Screen fotografía la zona de la pantalla que ocupa (para ver lo que tiene encima,
# como el HUD): hay que traerla delante antes.
param([string]$Title, [string]$Out, [switch]$Screen)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public struct RECT { public int L, T, R, B; }
}
"@
[W]::SetProcessDPIAware() | Out-Null
$found = [IntPtr]::Zero
[W]::EnumWindows({ param($h, $l)
  $sb = New-Object Text.StringBuilder 512
  [W]::GetWindowText($h, $sb, 512) | Out-Null
  if ([W]::IsWindowVisible($h) -and $sb.ToString().Contains($Title)) { $script:found = $h; return $false }
  return $true }, [IntPtr]::Zero) | Out-Null
if ($found -eq [IntPtr]::Zero) { Write-Error "No hay ninguna ventana con «$Title»"; exit 1 }
$r = New-Object W+RECT
[W]::GetWindowRect($found, [ref]$r) | Out-Null
$bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
$g = [Drawing.Graphics]::FromImage($bmp)
if ($Screen) { $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size) }
else { $dc = $g.GetHdc(); [W]::PrintWindow($found, $dc, 2) | Out-Null; $g.ReleaseHdc($dc) }
$bmp.Save($Out)
"$($r.L),$($r.T) $($bmp.Width)x$($bmp.Height) -> $Out"
