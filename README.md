# MotionDesk

Fonds d'écran vidéo animés pour Windows, rendus nativement par libmpv derrière les icônes du bureau.

État : **phases 1 à 4 terminées** (prototype, moteur, interface et bibliothèque, téléchargements) — voir [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) et [docs/TESTS.md](docs/TESTS.md).

## Prérequis

- Windows 10/11 x64, WebView2
- Node.js ≥ 20, Rust stable (MSVC), Windows SDK 10.0.x, MSVC Build Tools
- libmpv : `powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1`

## Commandes

```powershell
npm install
npm run tauri dev                 # application en développement
npm run tauri build               # installateur NSIS (src-tauri/target/release/bundle)

cd src-tauri
cargo test --lib                  # tests unitaires
cargo run --example make_test_video -- ../test-media/testsrc2-1080p.mp4 1920 1080 8
cargo test --test native_engine -- --ignored --test-threads=1 --nocapture   # tests natifs (bureau réel)
cargo run --example desktop_spike -- C:\chemin\video.mp4 30                # prototype sans interface
```

## Licence des dépendances

La build de libmpv utilisée est sous GPL ; voir la note dans `docs/ARCHITECTURE.md` avant toute distribution.
