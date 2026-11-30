# MotionDesk — Architecture

## Vue d'ensemble

```
┌──────────────────────────────┐      IPC (commands)       ┌────────────────────────────────────────┐
│  Frontend React/TS (WebView2)│ ───────────────────────▶ │  Backend Rust (Tauri 2)                 │
│  pages / components / stores │ ◀─────────────────────── │  commands/ → services métier            │
└──────────────────────────────┘     events (engine://*)   │                                        │
                                                           │  wallpaper/  ← orchestrateur            │
                                                           │     │  canal mpsc                       │
                                                           │     ▼                                   │
                                                           │  « desktop host thread » (Win32)        │
                                                           │     ├─ windows/desktop.rs  WorkerW/Progman│
                                                           │     ├─ fenêtre hôte par écran (HWND)    │
                                                           │     └─ video/player.rs  libmpv (wid=HWND)│
                                                           └────────────────────────────────────────┘
```

### Pourquoi un thread Win32 dédié
Les fenêtres de fond d'écran sont des fenêtres natives créées et pompées par un thread
qui possède sa propre boucle de messages. Elles sont donc indépendantes de la boucle
d'événements de Tauri/WebView2 : fermer ou masquer l'interface ne touche pas au fond.
Ce thread possède aussi une fenêtre *top-level invisible* qui reçoit les diffusions
système : `TaskbarCreated` (redémarrage d'Explorer), `WM_DISPLAYCHANGE`,
`WM_WTSSESSION_CHANGE` (verrouillage), `WM_POWERBROADCAST` (veille).

### Rendu vidéo
libmpv est chargé dynamiquement (`libmpv-2.dll`). Chaque écran possède une fenêtre hôte
enfant du bureau ; mpv y rend via `wid=<HWND>` avec `vo=gpu-next` (Direct3D 11) et
`hwdec=auto-safe`. Aucune balise `<video>` n'est utilisée pour le fond.
Le décodage FFmpeg est celui embarqué dans libmpv : miniatures (`vo=image`) et
métadonnées (propriétés mpv) passent par le même moteur — pas de binaire ffmpeg séparé.

### Intégration au bureau (windows/desktop.rs)
1. `SendMessageTimeout(Progman, 0x052C, 0xD, 0x1)` force Explorer à créer le `WorkerW`
   qui porte le fond statique.
2. Deux topologies sont gérées :
   * **Windows 10 / 11 ≤ 23H2** : `WorkerW` top-level placé juste derrière la fenêtre
     contenant `SHELLDLL_DefView` (icônes). Notre fenêtre devient enfant de ce `WorkerW`.
   * **Windows 11 24H2+** : `SHELLDLL_DefView` et `WorkerW` sont enfants de `Progman`.
     Notre fenêtre devient enfant de `Progman`, insérée dans l'ordre Z sous
     `SHELLDLL_DefView` et au-dessus du `WorkerW`.
3. La fenêtre hôte est `WS_CHILD | WS_DISABLED`, sans bordure : elle n'intercepte jamais
   les clics, qui restent gérés par la ListView des icônes.
4. Récupération : sur `TaskbarCreated` ou si la fenêtre parente disparaît (vérification
   `IsWindow` peu coûteuse toutes les 2 s), les fenêtres et instances mpv sont recréées
   puis la vidéo reprend à la même position.
5. À la fermeture, les fenêtres sont détruites et Explorer est invité à redessiner le fond
   statique (`SystemParametersInfo(SPI_SETDESKWALLPAPER)` avec la valeur actuelle).

## Données utilisateur

* `%APPDATA%\app.motiondesk.desktop\` : `motiondesk.db` (SQLite, WAL) et `thumbnails\<id>.jpg`.
* Journaux : `%LOCALAPPDATA%\app.motiondesk.desktop\logs\`.
* Copies de vidéos : `%USERPROFILE%\Videos\MotionDesk` (modifiable dans Paramètres).
* Une base illisible ou plus récente n'est jamais écrasée : l'application démarre sur une base
  temporaire et l'indique.

## Téléchargements (downloads/)

* `net.rs` : validation d'URL (http/https, pas d'identifiants, pas d'hôte local), classification
  IPv4/IPv6 (privé, lien local, CGNAT, réservé, IPv4 encapsulée, NAT64…), résolveur DNS filtrant :
  la connexion n'utilise que des adresses publiques déjà validées (pas de « DNS rebinding »).
* `http.rs` : client sans proxy ni redirection automatique, TLS Windows (Schannel) jamais désactivé ;
  redirections suivies manuellement (5 max, HTTPS→HTTP refusé, chaque cible revalidée) ; inspection par
  une requête `Range: bytes=0-63` (en-têtes + signature du conteneur en un aller-retour).
* `manager.rs` : fichier partiel dans `.motiondesk-partial`, reprise Range (3 fois max), limite de
  taille annoncée et effective, annulation, nom final sûr et unique, vérification libmpv puis import.
  Un fichier illisible est supprimé. Rien n'est jamais exécuté.
* Fournisseurs : seul le HTTP direct est implémenté ; l'ajout d'un fournisseur externe (type yt-dlp)
  est décrit dans `downloads/mod.rs` (processus séparé, arguments en tableau, même pipeline de contrôle).
* Le proxy système n'est pas utilisé (il contournerait le filtrage DNS) : limitation connue.

## Aperçus dans l'interface

Le protocole `asset:` est activé avec une portée vide ; seuls le dossier des miniatures et les
fichiers de la bibliothèque sont autorisés à l'exécution. Aucun autre fichier local n'est lisible
par la WebView.

## Arborescence

```
src/                      Frontend
  components/ pages/ hooks/ services/ stores/ types/ styles/
src-tauri/src/
  commands/     points d'entrée IPC (minces, valident puis délèguent)
  wallpaper/    orchestrateur + thread hôte Win32
  video/        binding libmpv (ffi.rs) + lecteur (player.rs)
  windows/      WorkerW/Progman, fenêtres natives, helpers Win32
  monitors/     énumération des écrans
  library/      import, copie, miniatures, Corbeille
  state.rs      état partagé (base, préférences, dernier fond par écran)
  downloads/    gestionnaire de téléchargements (phase 4)
  performance/  mesures CPU/RAM (GPU en phase 5)
  database/     SQLite : migrations versionnées, sauvegarde *.bak-vN avant migration
  settings/     préférences JSON tolérantes aux versions (serde default)
vendor/libmpv/  libmpv-2.dll (non versionnée, voir scripts/fetch-libmpv.ps1)
```

## Dépendances

| Composant | Rôle | Licence |
|---|---|---|
| Tauri 2, tao, wry | application, WebView2 | MIT/Apache-2.0 |
| windows (crate) | API Win32 | MIT/Apache-2.0 |
| libloading | chargement dynamique de libmpv | ISC |
| libmpv (build shinchiro) | lecture/décodage, FFmpeg intégré | **GPLv2+** (build avec composants GPL) |
| rusqlite (bundled) | persistance | MIT |
| React, Vite, Tailwind, Lucide | interface | MIT / ISC |

> ⚠️ Licence : la build shinchiro de libmpv est compilée en GPL. Distribuer MotionDesk
> avec cette DLL impose de distribuer MotionDesk sous licence compatible GPL (sources
> disponibles). Pour une distribution propriétaire, il faut une build LGPL de mpv/FFmpeg
> (`-Dgpl=false`, FFmpeg sans `--enable-gpl`). Voir `docs/LICENSES.md` (phase 6).
