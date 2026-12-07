# Builds the Windows release packages from target/release/prime-agent-desktop.exe:
#   dist/PrimeAgentDesktop-windows-x64.zip   portable: unzip anywhere and run
#   dist/PrimeAgentDesktop-Setup-x64.exe     Inno Setup installer (per-user by default)
#   dist/SHA256SUMS.txt                      SHA-256 of both
#
# Both carry the same tree:
#   prime-agent-desktop.exe   the app (all its icons and brand marks are embedded in the exe)
#   prime-agent\              the Prime Agent engine: Prime Intellect's official Windows payload,
#                             pinned below (MIT; its LICENSE and THIRD-PARTY-NOTICES.txt included)
#   uv\                       Astral's uv, which Prime Agent needs to set up its Python kernel
#                             (MIT OR Apache-2.0); the app adds it to Prime Agent's PATH only
#                             when the user has no uv of their own
#   NOTICE.txt                licences and sources
#
# Every download is checked against the SHA-256 pinned here. Bumping Prime Agent or uv means
# changing the version and its hash together (Prime Agent's release SHA256SUMS; uv's .sha256).
# Used by both workflows; runs locally too (needs ISCC.exe for the installer):
#   pwsh packaging/package.ps1 [-SkipInstaller]
param(
  [string]$Exe = "target/release/prime-agent-desktop.exe",
  [string]$Out = "dist",
  [switch]$SkipInstaller
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$PrimeAgentVersion = "0.10.7"
$PrimeAgentSha256 = "25582e88c54e19e19d0db4163ba6859d99e91a43e127082efd95146a9e2322dc"
$UvVersion = "0.13.12"
$UvSha256 = "12c4aa5774d2924cbc8b9b7a6b351951f9dfc5d7f11995742ed558434114bd1d"

$root = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $root
if (-not (Test-Path $Exe -PathType Leaf)) { throw "$Exe not found; run cargo build --release --locked first." }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "Prime Agent Desktop $version, Prime Agent $PrimeAgentVersion, uv $UvVersion"

function Get-Pinned([string]$Uri, [string]$File, [string]$Sha) {
  for ($i = 1; $i -le 3; $i++) {
    try { Invoke-WebRequest -Uri $Uri -OutFile $File; break }
    catch { if ($i -eq 3) { throw }; Start-Sleep -Seconds (5 * $i) }
  }
  $actual = (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLower()
  if ($actual -ne $Sha) { throw "SHA-256 mismatch for ${Uri}: got $actual, pinned $Sha" }
  Write-Host "verified $File"
}

Remove-Item -Recurse -Force $Out -ErrorAction SilentlyContinue
$work = Join-Path $Out "_work"
$stage = Join-Path $Out "Prime Agent Desktop"
New-Item -ItemType Directory -Force $work, $stage, (Join-Path $stage "prime-agent"), (Join-Path $stage "uv") | Out-Null

# Prime Agent: the official win32-x64 payload (prime-agent.exe with its prime-agent-runtime\
# and skills\ sidecars, which it finds next to itself).
$paTar = Join-Path $work "prime-agent.tar.gz"
Get-Pinned "https://github.com/PrimeIntellect-ai/prime-agent/releases/download/v$PrimeAgentVersion/prime-agent-$PrimeAgentVersion-win32-x64.tar.gz" $paTar $PrimeAgentSha256
tar -xzf $paTar -C (Join-Path $stage "prime-agent")
if ($LASTEXITCODE -ne 0) { throw "tar exited $LASTEXITCODE" }
# The upstream tarball stores epoch-0 timestamps on some runtime files; Inno Setup converts
# local timestamps on install, which pushes them before 1970-01-01 east of UTC and makes uv
# fail with "SystemTime must be later than UNIX_EPOCH". Normalize pre-2020 timestamps now.
$nowUtc = [DateTime]::UtcNow
$minUtc = [DateTime]::new(2020, 1, 1, 0, 0, 0, [DateTimeKind]::Utc)
Get-ChildItem -Path (Join-Path $stage "prime-agent") -Recurse -Force | ForEach-Object {
  if ($_.LastWriteTimeUtc -lt $minUtc) { $_.LastWriteTimeUtc = $nowUtc }
  if ($_.CreationTimeUtc -lt $minUtc) { $_.CreationTimeUtc = $nowUtc }
}
foreach ($f in "prime-agent.exe", "LICENSE", "THIRD-PARTY-NOTICES.txt", "prime-agent-runtime/pyproject.toml") {
  if (-not (Test-Path (Join-Path $stage "prime-agent/$f"))) { throw "Prime Agent payload lacks $f" }
}

# uv (its release zip carries no licence files; they come from the same tag).
$uvZip = Join-Path $work "uv.zip"
Get-Pinned "https://github.com/astral-sh/uv/releases/download/$UvVersion/uv-x86_64-pc-windows-msvc.zip" $uvZip $UvSha256
Expand-Archive -LiteralPath $uvZip -DestinationPath (Join-Path $stage "uv")
foreach ($l in "LICENSE-MIT", "LICENSE-APACHE") {
  Invoke-WebRequest -Uri "https://raw.githubusercontent.com/astral-sh/uv/$UvVersion/$l" -OutFile (Join-Path $stage "uv/$l")
}
if (-not (Test-Path (Join-Path $stage "uv/uv.exe"))) { throw "uv.exe missing" }

Copy-Item $Exe (Join-Path $stage "prime-agent-desktop.exe")
(Get-Content packaging/NOTICE.txt -Raw).Replace("{VERSION}", $version).Replace("{PRIME_AGENT_VERSION}", $PrimeAgentVersion).Replace("{UV_VERSION}", $UvVersion) |
  Set-Content -LiteralPath (Join-Path $stage "NOTICE.txt") -Encoding utf8

# Both bundled tools start.
& (Join-Path $stage "uv/uv.exe") --version
if ($LASTEXITCODE -ne 0) { throw "bundled uv.exe failed --version" }
& (Join-Path $stage "prime-agent/prime-agent.exe") --version
if ($LASTEXITCODE -ne 0) { throw "bundled prime-agent.exe failed --version (exit $LASTEXITCODE)" }

$fakeFiles = Get-ChildItem -Path $stage -Recurse -Force | Where-Object { $_.Name -like "*fake*" }
if ($fakeFiles) { throw "Refusing to package test-only fake binary: $($fakeFiles.FullName -join ', ')" }

$zip = Join-Path $Out "PrimeAgentDesktop-windows-x64.zip"
Compress-Archive -Path $stage -DestinationPath $zip -CompressionLevel Optimal
Write-Host "wrote $zip"

$artifacts = @($zip)
if (-not $SkipInstaller) {
  $iscc = (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source
  if (-not $iscc) {
    $iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") |
      Where-Object { Test-Path $_ } | Select-Object -First 1
  }
  if (-not $iscc) { throw "ISCC.exe (Inno Setup 6) not found; install it or pass -SkipInstaller." }
  if (-not (Select-String -Path "packaging/prime-agent-desktop.iss" -Pattern '^\s*RedirectionGuard\s*=\s*no\b' -Quiet)) {
    throw "packaging/prime-agent-desktop.iss must set RedirectionGuard=no (required for uv Python junctions on Windows)."
  }
  $isccVer = (Get-Item $iscc).VersionInfo.ProductVersion
  Write-Host "ISCC $isccVer"
  & $iscc /Qp "/DAppVersion=$version" "/DSourceDir=$((Resolve-Path $stage).Path)" "/DOutputDir=$((Resolve-Path $Out).Path)" "/DIconFile=$((Resolve-Path assets/brand/prime-agent.ico).Path)" packaging/prime-agent-desktop.iss
  if ($LASTEXITCODE -ne 0) { throw "ISCC exited $LASTEXITCODE" }
  $setup = Join-Path $Out "PrimeAgentDesktop-Setup-x64.exe"
  if (-not (Test-Path $setup)) { throw "$setup was not produced" }
  $artifacts += $setup
  Write-Host "wrote $setup"
}

$sums = foreach ($a in $artifacts) { "{0}  {1}" -f (Get-FileHash -LiteralPath $a -Algorithm SHA256).Hash.ToLower(), (Split-Path $a -Leaf) }
$sums | Set-Content -LiteralPath (Join-Path $Out "SHA256SUMS.txt") -Encoding ascii
$sums | Write-Host
Remove-Item -Recurse -Force $work
