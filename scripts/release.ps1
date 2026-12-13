# Prépare une release GitHub de MotionDesk : installateur signé + manifeste latest.json.
#
#   powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version 0.2.0 -Notes "Nouveautés…"
#
# -Version   (facultatif) nouvelle version : package.json, tauri.conf.json et Cargo.toml sont mis à jour.
# -Notes     texte affiché dans l'application (« Nouveautés de la version… »).
# -KeyPath   clé privée de signature (par défaut %USERPROFILE%\.tauri\motiondesk.key).
#            Mot de passe éventuel : variable d'environnement TAURI_SIGNING_PRIVATE_KEY_PASSWORD.
#
# Résultat dans release\v<version>\ : les 3 fichiers à joindre à la release GitHub, dont le tag
# doit être exactement v<version> :
#   MotionDesk_<version>_x64-setup.exe, MotionDesk_<version>_x64-setup.exe.sig, latest.json
param(
  [string]$Version = "",
  [string]$Notes = "",
  [string]$KeyPath = (Join-Path $env:USERPROFILE ".tauri\motiondesk.key"),
  [string]$Repo = "toftofpxs/MotionDesk"
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$utf8 = New-Object System.Text.UTF8Encoding($false)

function Set-FileVersion([string]$file, [string]$pattern, [string]$replacement) {
  $text = [IO.File]::ReadAllText($file, $utf8)
  $re = New-Object System.Text.RegularExpressions.Regex($pattern, "Multiline")
  if (-not $re.IsMatch($text)) { throw "version introuvable dans $file" }
  [IO.File]::WriteAllText($file, $re.Replace($text, $replacement, 1), $utf8)
}

$confPath = Join-Path $root "src-tauri\tauri.conf.json"
if ($Version) {
  if ($Version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') { throw "version invalide : $Version (attendu : 1.2.3)" }
  Set-FileVersion (Join-Path $root "package.json") '^(  "version": )"[^"]*"' "`${1}""$Version"""
  Set-FileVersion $confPath '^(  "version": )"[^"]*"' "`${1}""$Version"""
  Set-FileVersion (Join-Path $root "src-tauri\Cargo.toml") '^(version = )"[^"]*"' "`${1}""$Version"""
  "Version passée à $Version"
}
$Version = (Get-Content $confPath -Raw -Encoding UTF8 | ConvertFrom-Json).version

if (-not (Test-Path $KeyPath)) { throw "clé privée introuvable : $KeyPath (voir README, section Mises à jour)" }
$env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content $KeyPath -Raw).Trim()
if (-not $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD) { $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = "" }

Push-Location $root
try {
  npm run tauri build
  if ($LASTEXITCODE -ne 0) { throw "échec de la compilation" }
} finally { Pop-Location }

$exeName = "MotionDesk_${Version}_x64-setup.exe"
$nsis = Join-Path $root "src-tauri\target\release\bundle\nsis"
$exe = Join-Path $nsis $exeName
$sig = "$exe.sig"
if (-not (Test-Path $exe)) { throw "installateur introuvable : $exe" }
if (-not (Test-Path $sig)) { throw "signature introuvable : $sig (createUpdaterArtifacts / clé de signature ?)" }

$out = Join-Path $root "release\v$Version"
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item $exe, $sig $out -Force

$manifest = [ordered]@{
  version   = $Version
  notes     = $Notes
  pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
  platforms = [ordered]@{
    "windows-x86_64" = [ordered]@{
      signature = (Get-Content $sig -Raw).Trim()
      url       = "https://github.com/$Repo/releases/download/v$Version/$exeName"
    }
  }
}
[IO.File]::WriteAllText((Join-Path $out "latest.json"), ($manifest | ConvertTo-Json -Depth 5), $utf8)

""
"Release prête dans $out"
"Sur https://github.com/$Repo/releases/new :"
"  1. Tag : v$Version (exactement)"
"  2. Joindre les 3 fichiers : $exeName, $exeName.sig, latest.json"
"  3. Publier (pas en brouillon ni en pré-version : seule la « latest » est lue par l'application)"
