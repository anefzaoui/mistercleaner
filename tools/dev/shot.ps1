# Screenshots Mister Cleaner's client area on one section, without disturbing the desktop: a
# test copy opens on the top-left monitor (MCL_POS), not activated, with its own data folder, renders
# itself (PrintWindow, client area only) and is closed by its process id.
#   tools\dev\shot.ps1 -Section custom -Out shots\custom.png
# -Release takes a release build made with `--features dev` (`cargo build --release -p mcl-app
# --features dev`): a release reads MCL_DATA_DIR only with it, and without its own data folder
# the copy would use the installed copy's.
# Each run gets a data folder of its own (never shared with another run or copy) and puts back
# every environment variable it sets. -KeepLog keeps the copy's log beside the shot (<Out>.log).
# -Seed <folder> copies what is in that folder into the copy's data folder before it starts (a
# settings.json to start with, for example).
# -Data <folder> is the copy's data folder instead, made if it isn't there and left as it is: to close a
# copy and open another on what it saved. Never one that a running copy uses.
# -Size WxH opens the window at that client size at 100 % (MCL_SIZE: debug and `dev` builds), such as
# the reference screen's 1008x669 or a larger window, to check how the pages fill it.
param([Parameter(Mandatory)][string]$Section, [Parameter(Mandatory)][string]$Out,
  [int]$WaitMs = 2500, [switch]$Release, [switch]$KeepLog, [string]$Size = "", [string]$Seed = "", [string]$Data = "")
$ErrorActionPreference = "Stop"
# The window, frame and all, has to stay on the test monitor (1920x1080 at 100 %): a larger one
# would reach onto the monitors next to it, where people work. Checked before anything is set up.
if ($Size) {
  $z = if ($env:MCL_ZOOM) { [double]$env:MCL_ZOOM } else { 1.0 }
  $wh = @($Size -split "[xX]" | ForEach-Object { [double]$_.Trim() })
  if ($wh.Count -ne 2 -or $wh[0] * $z -gt 1880 -or $wh[1] * $z -gt 1000) {
    throw "-Size $Size at zoom $z doesn't fit the test monitor (at most 1880x1000 pixels)"
  }
  # Below the reference screen a page's content is cut off, and the app ignores such a size.
  if ($wh[0] -lt 1008 -or $wh[1] -lt 669) { throw "-Size $Size is smaller than the reference screen (1008x669)" }
}
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $PSScriptRoot "env.ps1")
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$exe = Join-Path $target ($(if ($Release) { "release" } else { "debug" }) + "\mistercleaner.exe")
if (-not (Test-Path $exe)) { throw "build first: $exe not found" }
Add-Type -AssemblyName System.Drawing
if (-not ("MclShot" -as [type])) {
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class MclShot {
  public delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(P f, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public static IntPtr Find(uint pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p);
      var sb = new StringBuilder(256); GetWindowText(h, sb, 256);
      if (p == pid && IsWindowVisible(h) && sb.ToString() == title) { found = h; return false; }
      return true; }, IntPtr.Zero);
    return found;
  }
}
"@
}
$own = -not $Data
$folder = if ($own) { Join-Path ([IO.Path]::GetTempPath()) ("mcl-shot-" + [guid]::NewGuid().ToString("N")) } else { $Data }
New-Item -ItemType Directory -Force $folder | Out-Null
if ($Seed) { Copy-Item -Path (Join-Path $Seed "*") -Destination $folder -Recurse }
# The variables this run sets, and what they were before it, to put back at the end.
$saved = @{}
foreach ($name in "MCL_DATA_DIR", "MCL_POS", "MCL_NO_FOREGROUND", "MCL_SIZE") {
  $saved[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
}
$env:MCL_DATA_DIR = $folder
# The top-left monitor (the one the maintainer set aside for test windows), never activated, and
# never brought forward by a second launch.
$env:MCL_POS = "-1900,-1060"
$env:MCL_NO_FOREGROUND = "1"
# Without -Size the default size, whatever the caller had set (an empty value removes it).
$env:MCL_SIZE = $Size
$p = $null
try {
  $p = Start-Process -FilePath $exe -ArgumentList "--section", $Section -PassThru
  Start-Sleep -Milliseconds $WaitMs
  $h = [MclShot]::Find([uint32]$p.Id, "Mister Cleaner")
  if ($h -eq [IntPtr]::Zero) { throw "no 'Mister Cleaner' window of process $($p.Id)" }
  $r = New-Object MclShot+RECT; [MclShot]::GetClientRect($h, [ref]$r) | Out-Null
  $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
  $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc()
  [MclShot]::PrintWindow($h, $hdc, 3) | Out-Null   # PW_CLIENTONLY | PW_RENDERFULLCONTENT
  $g.ReleaseHdc($hdc); $g.Dispose()
  $bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "client $($r.R - $r.L)x$($r.B - $r.T) -> $Out"
} finally {
  if ($p -and -not $p.HasExited) { $p.CloseMainWindow() | Out-Null; if (-not $p.WaitForExit(3000)) { Stop-Process -Id $p.Id } }
  $log = Join-Path $folder "logs\mcl.log"
  if ($KeepLog -and (Test-Path $log)) { Copy-Item -LiteralPath $log -Destination "$Out.log" }
  # The copy's crash monitor keeps the crashes and logs folders open until it ends, just after the
  # copy: wait for it (35 s at most, as a new start waits for the last copy), then remove the data folder. Still held then: that's an error.
  for ($i = 0; $own -and $i -lt 140 -and (Test-Path -LiteralPath $folder); $i++) {
    Remove-Item -LiteralPath $folder -Recurse -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $folder) { Start-Sleep -Milliseconds 250 }
  }
  if ($own -and (Test-Path -LiteralPath $folder)) { Remove-Item -LiteralPath $folder -Recurse -Force }
  foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name], "Process") }
}
