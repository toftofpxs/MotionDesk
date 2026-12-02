# Télécharge les outils du fournisseur « plateformes vidéo » dans vendor/tools :
#   yt-dlp.exe  (yt-dlp/yt-dlp, Unlicense)            — extraction des formats et téléchargement
#   deno.exe    (denoland/deno, MIT)                   — moteur JavaScript exigé par yt-dlp pour YouTube
#   ffmpeg.exe  (yt-dlp/FFmpeg-Builds, GPL)            — assemblage image + son (option « avec son »)
# Chaque fichier est vérifié par SHA-256 contre la somme publiée dans la même release ; aucune
# vérification ne peut être sautée.
# Usage : powershell -ExecutionPolicy Bypass -File scripts/fetch-tools.ps1 [-Only yt-dlp,deno,ffmpeg]
param([string[]]$Only = @("yt-dlp", "deno", "ffmpeg"))
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root "vendor\tools"
New-Item -ItemType Directory -Force $out | Out-Null
$headers = @{ "User-Agent" = "motiondesk-build" }

function Get-Release([string]$repo) {
  Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -Headers $headers
}

function Get-Asset($rel, [string]$name) {
  $a = $rel.assets | Where-Object { $_.name -eq $name } | Select-Object -First 1
  if (-not $a) { throw "fichier $name introuvable dans la release $($rel.tag_name)" }
  $a
}

# Somme attendue pour $name dans un fichier de sommes (« <hash>  <nom> » ou « <hash> *<nom> »).
function Find-Sum([string]$sums, [string]$name) {
  foreach ($line in ($sums -split "`n")) {
    $parts = $line.Trim() -split '\s+', 2
    if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $name) { return $parts[0].ToLowerInvariant() }
  }
  throw "somme SHA-256 de $name absente du fichier de sommes"
}

function Assert-Sum([string]$file, [string]$expected) {
  $actual = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLowerInvariant()
  if ($actual -ne $expected) { throw "SHA-256 invalide pour $(Split-Path -Leaf $file) : attendu $expected, obtenu $actual" }
}

function Get-Text([string]$url) {
  $r = Invoke-WebRequest $url -Headers $headers -UseBasicParsing
  if ($r.Content -is [byte[]]) { [Text.Encoding]::UTF8.GetString($r.Content) } else { $r.Content }
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("motiondesk-tools-" + [Guid]::NewGuid())
New-Item -ItemType Directory $tmp | Out-Null
try {
  if ($Only -contains "yt-dlp") {
    $rel = Get-Release "yt-dlp/yt-dlp"
    $exe = Get-Asset $rel "yt-dlp.exe"
    $sums = Get-Text (Get-Asset $rel "SHA2-256SUMS").browser_download_url
    $f = Join-Path $tmp "yt-dlp.exe"
    Invoke-WebRequest $exe.browser_download_url -OutFile $f -Headers $headers
    Assert-Sum $f (Find-Sum $sums "yt-dlp.exe")
    Copy-Item $f (Join-Path $out "yt-dlp.exe") -Force
    "yt-dlp $($rel.tag_name) vérifié et installé"
  }
  if ($Only -contains "deno") {
    $rel = Get-Release "denoland/deno"
    $name = "deno-x86_64-pc-windows-msvc.zip"
    $zip = Join-Path $tmp $name
    Invoke-WebRequest (Get-Asset $rel $name).browser_download_url -OutFile $zip -Headers $headers
    $sumText = Get-Text (Get-Asset $rel "$name.sha256sum").browser_download_url
    # Format : soit « <hash>  <nom> », soit la sortie de Get-FileHash (Windows).
    $m = [regex]::Match($sumText, '\b[0-9a-fA-F]{64}\b')
    if (-not $m.Success) { throw "somme SHA-256 de $name illisible" }
    Assert-Sum $zip $m.Value.ToLowerInvariant()
    $dir = Join-Path $tmp "deno"
    Expand-Archive $zip $dir
    Copy-Item (Join-Path $dir "deno.exe") (Join-Path $out "deno.exe") -Force
    "deno $($rel.tag_name) vérifié et installé"
  }
  if ($Only -contains "ffmpeg") {
    $rel = Get-Release "yt-dlp/FFmpeg-Builds"
    $name = "ffmpeg-master-latest-win64-gpl.zip"
    $zip = Join-Path $tmp $name
    Invoke-WebRequest (Get-Asset $rel $name).browser_download_url -OutFile $zip -Headers $headers
    $sums = Get-Text (Get-Asset $rel "checksums.sha256").browser_download_url
    Assert-Sum $zip (Find-Sum $sums $name)
    $dir = Join-Path $tmp "ffmpeg"
    Expand-Archive $zip $dir
    $bin = Get-ChildItem -Recurse -Path $dir -Filter "ffmpeg.exe" | Select-Object -First 1
    if (-not $bin) { throw "ffmpeg.exe absent de l'archive" }
    Copy-Item $bin.FullName (Join-Path $out "ffmpeg.exe") -Force
    "ffmpeg ($($rel.tag_name)) vérifié et installé"
  }
} finally { Remove-Item -Recurse -Force $tmp }
