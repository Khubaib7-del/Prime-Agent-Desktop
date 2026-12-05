# Launches the built app with no Prime Agent binary (the shell opens in its idle, empty state),
# sizes its window, captures it to a PNG and closes the app.
# -Open palette | mention[:query] | settings[:<page>[/<provider>]] | pane:<tab>[+wide][+menu]
# | composer:plus | composer:model | attach:<path>,<path>[;<draft text>][#plus]
# | rowmenu[:copy] (the active thread's row menu, with its Copy submenu) | projectmenu
# sets PRIME_DESKTOP_OPEN so the command palette, the @ popover, a Settings page (general,
# appearance, ..., providers, providers/openrouter), the right pane (on review / files /
# subagents / context, wide, with its + menu open, subagent rows expanded), a composer menu, or
# attached files and a typed draft (paths relative to the repository) is in the capture.
# -Replay <fixture.jsonl> sets PRIME_DESKTOP_REPLAY so the launch session replays a recorded ACP
# stream (labelled as a replay in the app) instead of starting Prime Agent.
# -Theme light|dark|system sets PRIME_DESKTOP_THEME for this run (nothing is saved).
# -Update available|downloading|ready|failed sets PRIME_DESKTOP_SCREENSHOT_UPDATE, which debug
# builds only read: a made-up v9.9.9 update in that state (title-bar pill, Settings > General),
# with nothing fetched or run.
# -Size WxH (default 1280x720, MiniMax's reference window) places the window at the top-left at
# that size and captures just the window when the screen is big enough; otherwise the window is
# maximized and the whole screen captured.
# Used by the Windows CI job; runs locally too: pwsh scripts/ci-screenshot.ps1 [-Open palette]
param(
  [string]$Exe = "target/debug/prime-agent-desktop.exe",
  [string]$Out = "screenshot.png",
  [int]$Wait = 10,
  [string]$Open = "",
  [string]$Replay = "",
  [string]$Theme = "",
  [string]$Update = "",
  [string]$Size = "1280x720"
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Win32 {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int x, int y, int w, int h, bool repaint);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hWnd, int attr, out RECT rect, int size);
}
"@
[Win32]::SetProcessDPIAware() | Out-Null
$env:PRIME_AGENT_PATH = "prime-agent-missing.exe"
if ($Open) { $env:PRIME_DESKTOP_OPEN = $Open } else { Remove-Item Env:PRIME_DESKTOP_OPEN -ErrorAction SilentlyContinue }
if ($Replay) { $env:PRIME_DESKTOP_REPLAY = (Resolve-Path $Replay).Path } else { Remove-Item Env:PRIME_DESKTOP_REPLAY -ErrorAction SilentlyContinue }
if ($Update) { $env:PRIME_DESKTOP_SCREENSHOT_UPDATE = $Update } else { Remove-Item Env:PRIME_DESKTOP_SCREENSHOT_UPDATE -ErrorAction SilentlyContinue }
if ($Theme) { $env:PRIME_DESKTOP_THEME = $Theme } else { Remove-Item Env:PRIME_DESKTOP_THEME -ErrorAction SilentlyContinue }
$app = Start-Process -FilePath $Exe -PassThru
try {
  Start-Sleep -Seconds $Wait
  $app.Refresh()
  if ($app.HasExited) { throw "The app exited early with code $($app.ExitCode)." }
  $handle = $app.MainWindowHandle
  $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $region = $screen
  $width = 0; $height = 0
  if ($Size -match '^(\d+)x(\d+)$') { $width = [int]$Matches[1]; $height = [int]$Matches[2] }
  if ($handle -ne [IntPtr]::Zero) {
    if ($width -gt 0 -and $screen.Width -ge $width -and $screen.Height -ge $height) {
      [Win32]::ShowWindow($handle, 9) | Out-Null   # SW_RESTORE
      [Win32]::MoveWindow($handle, 0, 0, $width, $height, $true) | Out-Null
      [Win32]::SetForegroundWindow($handle) | Out-Null
      Start-Sleep -Seconds 3
      # The visible frame (DWMWA_EXTENDED_FRAME_BOUNDS), not the invisible resize borders.
      $rect = New-Object Win32+RECT
      if ([Win32]::DwmGetWindowAttribute($handle, 9, [ref]$rect, 16) -ne 0) { [Win32]::GetWindowRect($handle, [ref]$rect) | Out-Null }
      $region = New-Object System.Drawing.Rectangle $rect.Left, $rect.Top, ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top)
    } else {
      if ($width -gt 0) { Write-Warning "Screen $($screen.Width)x$($screen.Height) is smaller than $Size; maximizing instead." }
      [Win32]::ShowWindow($handle, 3) | Out-Null   # SW_MAXIMIZE
      [Win32]::SetForegroundWindow($handle) | Out-Null
      Start-Sleep -Seconds 3
    }
  } else {
    Write-Warning "No main window handle; capturing the screen as it is."
  }
  $bitmap = New-Object System.Drawing.Bitmap $region.Width, $region.Height
  $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
  $graphics.CopyFromScreen($region.Location, [System.Drawing.Point]::Empty, $region.Size)
  $bitmap.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
  $graphics.Dispose(); $bitmap.Dispose()
  Write-Host "Saved $Out ($($region.Width)x$($region.Height))"
} finally {
  if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force }
}
