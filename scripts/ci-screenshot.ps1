# Launches the built app with no Prime Agent binary (the shell opens in its idle, empty state),
# maximizes its window, captures the primary screen to screenshot.png and closes the app.
# -Open palette | mention[:query] | settings:providers | pane:<tab>[+wide][+menu] sets
# PRIME_DESKTOP_OPEN so the command palette, the @ popover, Settings > Providers or the right pane
# (on review / files / subagents, wide, with its + menu open, subagent rows expanded) is in the
# capture. -Replay <fixture.jsonl> sets PRIME_DESKTOP_REPLAY so the launch session replays a
# recorded ACP stream (labelled as a replay in the app) instead of starting Prime Agent.
# Used by the Windows CI job; runs locally too: pwsh scripts/ci-screenshot.ps1 [-Open palette]
param(
  [string]$Exe = "target/debug/prime-agent-desktop.exe",
  [string]$Out = "screenshot.png",
  [int]$Wait = 10,
  [string]$Open = "",
  [string]$Replay = ""
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Win32 {
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[Win32]::SetProcessDPIAware() | Out-Null
$env:PRIME_AGENT_PATH = "prime-agent-missing.exe"
if ($Open) { $env:PRIME_DESKTOP_OPEN = $Open } else { Remove-Item Env:PRIME_DESKTOP_OPEN -ErrorAction SilentlyContinue }
if ($Replay) { $env:PRIME_DESKTOP_REPLAY = (Resolve-Path $Replay).Path } else { Remove-Item Env:PRIME_DESKTOP_REPLAY -ErrorAction SilentlyContinue }
$app = Start-Process -FilePath $Exe -PassThru
try {
  Start-Sleep -Seconds $Wait
  $app.Refresh()
  if ($app.HasExited) { throw "The app exited early with code $($app.ExitCode)." }
  $handle = $app.MainWindowHandle
  if ($handle -ne [IntPtr]::Zero) {
    [Win32]::ShowWindow($handle, 3) | Out-Null   # SW_MAXIMIZE
    [Win32]::SetForegroundWindow($handle) | Out-Null
    Start-Sleep -Seconds 3
  } else {
    Write-Warning "No main window handle; capturing the screen as it is."
  }
  $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bitmap = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
  $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
  $graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
  $bitmap.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
  $graphics.Dispose(); $bitmap.Dispose()
  Write-Host "Saved $Out ($($bounds.Width)x$($bounds.Height))"
} finally {
  if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force }
}
