# Télécharge libmpv-2.dll (build Windows de shinchiro, référencée par mpv.io) dans vendor/libmpv.
# Usage : powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1 [-Tag 20261111]
param([string]$Tag = "")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$api = "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/" + ($(if ($Tag) { "tags/$Tag" } else { "latest" }))
$rel = Invoke-RestMethod $api -Headers @{ "User-Agent" = "motiondesk-build" }
$asset = $rel.assets | Where-Object { $_.name -match '^mpv-dev-x86_64-\d{8}-git-[0-9a-f]+\.7z$' } | Select-Object -First 1
if (-not $asset) { throw "archive mpv-dev introuvable dans la release $($rel.tag_name)" }
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("libmpv-" + [Guid]::NewGuid())
New-Item -ItemType Directory $tmp | Out-Null
try {
  $archive = Join-Path $tmp $asset.name
  Invoke-WebRequest $asset.browser_download_url -OutFile $archive
  & "$env:WINDIR\System32\tar.exe" -xf $archive -C $tmp
  New-Item -ItemType Directory -Force (Join-Path $root "vendor\libmpv") | Out-Null
  Copy-Item (Join-Path $tmp "libmpv-2.dll") (Join-Path $root "vendor\libmpv\libmpv-2.dll") -Force
  "libmpv-2.dll ($($rel.tag_name)) installée dans vendor\libmpv"
} finally { Remove-Item -Recurse -Force $tmp }
