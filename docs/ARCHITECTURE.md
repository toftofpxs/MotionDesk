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

## Suspension automatique et multi-écrans (phase 5)

* `windows/activity.rs` : hooks WinEvent hors processus (premier plan, réduction, affichage/masquage,
  fin de déplacement, changement de position, masquage DWM), installés **seulement** quand un fond est
  affecté. Chaque rafale réarme un minuteur de 200 ms ; une seule analyse (`EnumWindows`) suit.
  Fenêtres ignorées : invisibles, réduites, masquées par DWM (autres bureaux virtuels), transparentes
  aux clics (surcouches), fenêtres outils, coquille Windows.
* Deux niveaux : **pause** d'un écran masqué (plein écran ou fenêtre agrandie : mpv ne décode plus,
  reprise immédiate) ; **suspension** (jeu, verrouillage, veille, batterie, manuelle : lecteurs détruits).
* Jeu : `SHQueryUserNotificationState` (plein écran D3D exclusif), dossier d'un magasin de jeux
  (Steam, Epic, GOG, Xbox…, lanceurs exclus), ou liste d'exécutables de l'utilisateur.
* Écrans : identifiant stable = chemin d'interface du moniteur ; anciennes clés GDI migrées.
  Mode étendu : un seul lecteur sur le rectangle englobant tous les écrans.
* `performance/` : CPU/RAM du processus et du système, GPU via PDH (`GPU Engine`, `GPU Process Memory`,
  agrégation identique au Gestionnaire des tâches). Échantillonné uniquement page Performances ouverte.

## Personnalisation (clock/, lockscreen/, commands/personalize.rs)

* **Horloge** : aucune fenêtre ajoutée. Le texte (jour, heure, date) est une surcouche OSD de chaque
  lecteur mpv (`osd-overlay`, format `ass-events`), donc dans la couche du fond, sous les icônes.
  `clock::ass_event` construit l'événement ASS (police `\fn`, espacement `\fsp`, couleur, opacité,
  ombre, ancrage `\an` + `\pos`) ; tailles et marges en % de l'écran. Minuteur de 1 s sur le thread
  hôte, armé seulement si l'horloge est active et qu'un lecteur tourne ; le texte n'est renvoyé à mpv
  que s'il change. En mode étendu, un événement par écran physique. Polices : celles du système
  (DirectWrite) + `<données>/fonts` (import .ttf/.otf, table `name` lue avec contrôle des bornes),
  transmis via `osd-fonts-dir` ; un import recrée les lecteurs. Limite : libass ne reconnaît pas les
  instances nommées des polices variables (« Bahnschrift Light ») → famille principale.
* **Icônes du bureau** : même commande que le menu contextuel du bureau (`WM_COMMAND 0x7402` à
  `SHELLDLL_DefView`), état lu par `SHGetSetSettings(SSF_HIDEICONS)`. Réaffichées à la fermeture si
  c'est MotionDesk qui les a masquées.
* **Barre des tâches** (`windows/taskbar.rs`, appliquée par le thread hôte) : *Masquée* =
  `SHAppBarMessage(ABM_SETSTATE, ABS_AUTOHIDE)` (réglage officiel, désactivé à la fermeture si
  MotionDesk l'a activé) ; *Transparente* = accent DWM non documenté
  (`SetWindowCompositionAttribute`, `ACCENT_ENABLE_TRANSPARENTGRADIENT`) sur `Shell_TrayWnd` /
  `Shell_SecondaryTrayWnd`, réappliqué au contrôle de santé (2 s), aux rafales d'activité et au
  redémarrage d'Explorer. Expérimental : sur les Windows 11 récents la barre XAML peut dessiner son
  propre fond (TranslucentTB injecte alors du code dans Explorer, ce que MotionDesk ne fait pas).
* **Écran de verrouillage** : Windows n'accepte qu'une image fixe. L'image courante de la vidéo de
  l'écran principal (ou du mode étendu) est extraite en pleine définition (`probe::extract_frame`,
  mpv `vo=image`) puis appliquée via WinRT `LockScreen.SetImageFileAsync`, à l'activation et après
  chaque nouveau fond. L'image d'origine est sauvegardée (`<données>/lockscreen/original.jpg`) à la
  première activation et rétablie à la désactivation (« Windows à la une » doit être réactivé à la
  main dans les Paramètres).
* Outil de vérification sans effet sur le système : `cargo run --example clock_spike -- <vidéo> <dossier>`.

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
* `analyze_url` : inspection HTTP d'abord ; si la réponse est une page web (ou si le serveur refuse le
  client), analyse par yt-dlp. Une adresse locale ou privée n'est jamais transmise à yt-dlp.

## Plateformes vidéo (downloads/media/)

* Outils livrés dans l'installation (`<ressources>/tools`, récupérés par `scripts/fetch-tools.ps1` avec
  vérification SHA-256) : **yt-dlp** (extraction), **Deno** (moteur JavaScript exigé par yt-dlp pour
  YouTube depuis 2025.11), **ffmpeg** (assemblage image + son, utilisé seulement si « Inclure le son »).
* Mise à jour : `yt-dlp -U` sur une copie dans `<données>/tools` (prioritaire dès qu'elle existe) ;
  le dossier d'installation n'est jamais modifié. Cache de yt-dlp dans `<données>/tools/cache`.
* Appel : processus direct, sans console, arguments en tableau, URL après `--`, `--ignore-config`,
  `--no-plugin-dirs`, uniquement le Deno livré (`--no-js-runtimes --js-runtimes deno:<chemin>`).
  Chaque processus est rattaché à un *job object* Windows (`KILL_ON_JOB_CLOSE`) : l'annulation arrête
  aussi ffmpeg et Deno.
* Analyse (`-J`) : variantes dédoublonnées par (codec, définition, i/s, HDR, son), HTTP progressif
  préféré au HLS, pistes audio « DRC » écartées. Recommandation par définition : SDR, puis codec
  **décodé par le GPU** (profils D3D11 lus par `video/hwdecode.rs`), AV1 > VP9 > HEVC > H.264 si
  matériel, H.264 d'abord sinon. YouTube plafonne à 60 i/s ; au-delà de 1080p : VP9 ou AV1 seulement.
* Téléchargement dans `.motiondesk-partial/media-<id>-<horodatage>/`, progression par flux
  (`--progress-template`, stdout), étapes de post-traitement sur stderr (statut `processing`),
  `--max-filesize` + contrôle de la somme reçue, puis même import que le HTTP direct.
  Conteneur : mp4 (H.264 + AAC), webm (VP9/AV1 + Opus), sinon mkv.
* Limite connue : le filtrage DNS anti-rebinding ne s'applique pas au trafic de yt-dlp (seule l'URL
  saisie est validée).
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
  downloads/    gestionnaire de téléchargements (phase 4) ; media/ = yt-dlp
  performance/  mesures CPU/RAM (GPU en phase 5)
  database/     SQLite : migrations versionnées, sauvegarde *.bak-vN avant migration
  settings/     préférences JSON tolérantes aux versions (serde default)
vendor/libmpv/  libmpv-2.dll (non versionnée, voir scripts/fetch-libmpv.ps1)
vendor/tools/   yt-dlp.exe, deno.exe, ffmpeg.exe (non versionnés, voir scripts/fetch-tools.ps1)
```

## Dépendances

| Composant | Rôle | Licence |
|---|---|---|
| Tauri 2, tao, wry | application, WebView2 | MIT/Apache-2.0 |
| windows (crate) | API Win32 | MIT/Apache-2.0 |
| libloading | chargement dynamique de libmpv | ISC |
| libmpv (build shinchiro) | lecture/décodage, FFmpeg intégré | **GPLv2+** (build avec composants GPL) |
| rusqlite (bundled) | persistance | MIT |
| yt-dlp | extraction des vidéos des plateformes | Unlicense (domaine public) |
| Deno | moteur JavaScript pour yt-dlp | MIT |
| ffmpeg (build yt-dlp/FFmpeg-Builds, gpl) | assemblage image + son | **GPLv3** |
| React, Vite, Tailwind, Lucide | interface | MIT / ISC |

> ⚠️ Licence : la build shinchiro de libmpv est compilée en GPL. Distribuer MotionDesk
> avec cette DLL impose de distribuer MotionDesk sous licence compatible GPL (sources
> disponibles). Pour une distribution propriétaire, il faut une build LGPL de mpv/FFmpeg
> (`-Dgpl=false`, FFmpeg sans `--enable-gpl`). Voir `docs/LICENSES.md` (phase 6).
