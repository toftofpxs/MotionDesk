# MotionDesk

Fonds d'écran vidéo animés pour Windows, rendus nativement par libmpv derrière les icônes du bureau.

[Télécharger MotionDesk pour Windows (installateur .exe)](https://github.com/toftofpxs/MotionDesk/releases/download/v0.2.0/MotionDesk_0.2.0_x64-setup.exe)

État : **phases 1 à 5 terminées** (prototype, moteur, interface et bibliothèque, téléchargements, optimisation et multi-écrans) — voir [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) et [docs/TESTS.md](docs/TESTS.md).

## Prérequis

- Windows 10/11 x64, WebView2
- Node.js ≥ 20, Rust stable (MSVC), Windows SDK 10.0.x, MSVC Build Tools
- libmpv : `powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1`
- yt-dlp, Deno, ffmpeg (téléchargement depuis YouTube, Vimeo…) : `powershell -ExecutionPolicy Bypass -File scripts/fetch-tools.ps1`
  (sommes SHA-256 vérifiées ; ~300 Mo, inclus dans l'installateur)

## Commandes

```powershell
npm install
npm run tauri dev                 # application en développement
npm run tauri build               # installateur NSIS (src-tauri/target/release/bundle)

cd src-tauri
cargo test --lib                  # tests unitaires
cargo run --example make_test_video -- ../test-media/testsrc2-1080p.mp4 1920 1080 8
cargo test --test native_engine -- --ignored --test-threads=1 --nocapture   # tests natifs (bureau réel)
cargo test --test media -- --ignored --test-threads=1 --nocapture           # yt-dlp réel (Internet)
cargo run --example desktop_spike -- C:\chemin\video.mp4 30                # prototype sans interface
```

## Mises à jour (GitHub Releases)

L'application lit `https://github.com/toftofpxs/MotionDesk/releases/latest/download/latest.json`
au démarrage puis toutes les 6 h (désactivable dans Paramètres › Mises à jour). Si une version plus
récente existe, elle affiche « Nouvelle mise à jour disponible » ; l'installateur est téléchargé,
sa signature vérifiée avec la clé publique de `tauri.conf.json`, puis lancé en mode passif
(le bureau est restauré, l'application se ferme et redémarre).

Clé de signature : `%USERPROFILE%\.tauri\motiondesk.key` (privée, **hors du dépôt, à sauvegarder** :
sans elle, plus aucune mise à jour ne pourra être publiée pour les installations existantes).

Publier une version :

```powershell
powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version 0.2.0 -Notes "Correctifs et nouveautés"
```

Puis créer une release GitHub avec le tag **`v0.2.0`** et y joindre les 3 fichiers de
`release\v0.2.0\` : `MotionDesk_0.2.0_x64-setup.exe`, son `.sig` et `latest.json`.
La release doit être publiée (ni brouillon, ni pré-version). À chaque nouvelle version,
mettre aussi à jour le lien de téléchargement en haut de ce README avec le nom et le tag du nouvel installateur.

## Licence des dépendances

La build de libmpv utilisée est sous GPL ; voir la note dans `docs/ARCHITECTURE.md` avant toute distribution.
