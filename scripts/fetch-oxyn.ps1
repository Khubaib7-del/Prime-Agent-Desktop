# Fetches Oxyn at the pinned rev into vendor\oxyn and overlays Oxyn Pro on it (needs access to
# ismailqureshi72/oxyn-pro through your git credentials). vendor\ is gitignored: Pro never gets committed.
param([string]$Rev = "dc100259e577069321fb8020f01097ec1d6dc3a7", [switch]$Free)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$vendor = Join-Path $root "vendor"
$oxyn = Join-Path $vendor "oxyn"
New-Item -ItemType Directory -Force $vendor | Out-Null
if (-not (Test-Path (Join-Path $oxyn ".git"))) {
  if (Test-Path $oxyn) { Remove-Item -Recurse -Force $oxyn }
  git clone https://github.com/ismailqureshi72/Oxyn.git $oxyn
}
git -C $oxyn fetch --quiet origin
git -C $oxyn checkout --quiet --force $Rev
git -C $oxyn clean -fdq
if ($Free) { Write-Host "Oxyn free set at $Rev"; exit 0 }
$pro = Join-Path $vendor "_pro_src"
if (Test-Path $pro) { git -C $pro pull --quiet } else { git clone --quiet https://github.com/ismailqureshi72/oxyn-pro.git $pro }
Get-ChildItem -Force $pro | Where-Object Name -ne ".git" | Copy-Item -Destination $oxyn -Recurse -Force
if (-not (Test-Path (Join-Path $oxyn ".oxyn-pro"))) { throw "Pro overlay failed: .oxyn-pro marker missing" }
Write-Host "Oxyn $Rev with Pro overlaid in vendor\oxyn"
