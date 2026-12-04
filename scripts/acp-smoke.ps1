# Starts a Prime Agent engine the way the app does (`prime-agent --mode acp`, JSON-RPC over
# stdio), sends the app's own ACP `initialize` request and checks the reply: protocolVersion 1
# and agentCapabilities present. Needs no provider or API key. Afterwards stops every
# prime-agent process started from the engine's folder (`--mode acp` may start the daemon).
# Used by CI on the bundled engine:
#   pwsh scripts/acp-smoke.ps1 -Engine "dist/Prime Agent Desktop/prime-agent/prime-agent.exe"
param(
  [Parameter(Mandatory)] [string]$Engine,
  [int]$TimeoutSeconds = 90
)
$ErrorActionPreference = "Stop"
$Engine = (Resolve-Path $Engine).Path
$engineDir = Split-Path $Engine -Parent
$work = Join-Path ([IO.Path]::GetTempPath()) "acp-smoke-$PID"
New-Item -ItemType Directory -Force $work | Out-Null

$psi = [Diagnostics.ProcessStartInfo]::new($Engine)
$psi.ArgumentList.Add("--mode"); $psi.ArgumentList.Add("acp")
$psi.WorkingDirectory = $work
$psi.UseShellExecute = $false
$psi.RedirectStandardInput = $true
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
$p = [Diagnostics.Process]::Start($psi)
$stderr = $p.StandardError.ReadToEndAsync()
try {
  $init = '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"prime-agent-desktop","version":"ci-smoke"}}}'
  $p.StandardInput.WriteLine($init)
  $p.StandardInput.Flush()
  $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
  $reply = $null
  while (-not $reply) {
    $left = $deadline - [DateTime]::UtcNow
    if ($left -le [TimeSpan]::Zero) { throw "no initialize reply within $TimeoutSeconds s" }
    $line = $p.StandardOutput.ReadLineAsync()
    if (-not $line.Wait($left)) { throw "no initialize reply within $TimeoutSeconds s" }
    if ($null -eq $line.Result) { throw "the engine closed stdout (exit code $(if ($p.HasExited) { $p.ExitCode } else { 'running' }))" }
    $text = $line.Result.Trim()
    if (-not $text.StartsWith("{")) { Write-Host "engine stdout: $text"; continue }
    $frame = $text | ConvertFrom-Json
    if ($frame.id -eq 1) { $reply = $frame } else { Write-Host "frame: $text" }
  }
  if ($reply.error) { throw "initialize failed: $($reply.error | ConvertTo-Json -Compress -Depth 8)" }
  if ($reply.result.protocolVersion -ne 1) { throw "unexpected protocolVersion $($reply.result.protocolVersion)" }
  if ($null -eq $reply.result.agentCapabilities) { throw "reply has no agentCapabilities" }
  $summary = $reply.result | ConvertTo-Json -Compress -Depth 8
  Write-Host "ACP initialize OK: $summary"
  if ($env:GITHUB_STEP_SUMMARY) {
    "Bundled Prime Agent answered ACP initialize (protocolVersion 1).`n`n``````json`n$summary`n``````" | Add-Content $env:GITHUB_STEP_SUMMARY
  }
} catch {
  if ($p.HasExited -and $stderr.Wait(2000)) { Write-Host "engine stderr:`n$($stderr.Result)" }
  throw
} finally {
  try { $p.StandardInput.Close() } catch {}
  if (-not $p.WaitForExit(5000)) { $p.Kill($true) }
  Get-Process prime-agent -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($engineDir, [StringComparison]::OrdinalIgnoreCase) } |
    Stop-Process -Force -ErrorAction SilentlyContinue
  Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
