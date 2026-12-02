# MotionDesk — Tests

## Automatisés

| Commande | Contenu |
|---|---|
| `cd src-tauri && cargo test --lib` | Logique métier : validation des chemins et des limites de cadence, modes de cadrage, filtre de cadence, codes de suspension, mesures CPU/RAM. |
| `cd src-tauri && cargo test --test native_engine -- --ignored --test-threads=1 --nocapture` | **Natif, modifie le bureau réel** : lecture derrière les icônes, muet au démarrage, pause/reprise, son, volume, cadrage, boucle, arrêt/restauration, fichier manquant. |
| `npm run typecheck` | Typage du frontend. |
| `cd src-tauri && cargo test --lib moves_file_to_recycle_bin -- --ignored` | Envoi réel d'un fichier temporaire à la Corbeille. |
| `cd src-tauri && cargo test --test downloads -- --test-threads=1` | Téléchargements contre un serveur HTTP local réel (voir ci-dessous). |
| `cd src-tauri && cargo test --test downloads -- --ignored --nocapture` | Internet réel : téléchargement d'une vidéo libre, page web détectée, certificats invalides refusés. |
| `cd src-tauri && cargo test --test media -- --ignored --test-threads=1 --nocapture` | **Internet réel, yt-dlp** : outils présents, analyse d'une vidéo YouTube 4K60 (variantes, recommandation GPU), adresses locales refusées, téléchargement 144p + son (assemblage ffmpeg), annulation (processus tués, dossier de travail supprimé), limite de taille. `MEDIA_TEST_URL` pour une autre vidéo. |

### Résultats plateformes vidéo (yt-dlp 2026.11.23, Deno 2.9.8, GPU sans AV1 matériel)

| Scénario | Résultat |
|---|---|
| Analyse YouTube 4K60 HDR (5 s) | 34 variantes de 144p à 2160p60 ; VP9 SDR conseillé à chaque définition (AV1 n'existe qu'en HDR et n'est pas décodé par ce GPU) |
| 144p H.264 + son | mp4 de 7,9 Mo, statut « assemblage » observé, dossier de travail supprimé |
| Annulation d'un 4K en cours | annulé en < 1 s, aucun yt-dlp/ffmpeg/Deno restant, dossier supprimé |
| Limite 10 Mo, variante de 120 Mo | refus immédiat « trop volumineux » |

### Résultats de la phase 4 (téléchargements)

| Scénario (serveur local) | Résultat |
|---|---|
| Inspection : MP4 direct, octet-stream + `filename*` UTF-8, page HTML, PNG, 404, redirection | type, nom (« Mon clip été.mp4 »), taille et reprise corrects |
| Téléchargement complet | fichier identique octet pour octet, analysé par libmpv, miniature, ajouté à la bibliothèque |
| Même URL deux fois | « … (2).mp4 », aucun écrasement |
| Coupure à 50 % avec Range | reprise automatique, fichier identique |
| Coupure sans Range | échec signalé : « Téléchargement interrompu à 49 % : connexion fermée avant la fin du transfert — ce serveur ne permet pas la reprise » ; aucun fichier résiduel |
| Annulation en cours | statut annulé, fichier partiel supprimé, bibliothèque inchangée |
| Redirection vers 10.0.0.1, 169.254.169.254, `file://`, boucle | refusées |
| 127.0.0.1 / localhost avec la politique de l'application | refusés **sans aucune connexion** au serveur |
| Page web, image, faux MP4 (HTML servi en `video/mp4`) | refusés ; le faux fichier est supprimé après échec de l'analyse libmpv |
| Taille annoncée 10 Go (limite 1 Mo) / taille non annoncée dépassant la limite | refus immédiat / arrêt pendant le flux, rien de conservé |
| Internet : Big Buck Bunny 1 Mo (CC BY) | téléchargé, importé (640×360, 10 s) |
| Internet : certificats expiré / mauvais hôte / auto-signé | connexion refusée |

Tests unitaires de la phase 3 : base SQLite (CRUD, doublons, réouverture sans perte, refus d'une base plus récente, sauvegarde avant migration), préférences (valeurs par défaut, compatibilité JSON ascendante/descendante, valeur corrompue conservée), import réel avec copie et miniature, dédoublonnage, noms de fichiers dangereux, analyse libmpv (1920×1080, h264, 8 s, 30 i/s, JPEG valide), rejet d'un faux MP4.

Outil : `cargo run --example import -- <vidéos…>` importe dans la bibliothèque réelle (même code que l'application).

Prérequis du test natif :
```
cargo run --example make_test_video -- ../test-media/testsrc2-1080p.mp4 1920 1080 8
cargo run --example make_test_video -- ../test-media/testsrc2-1080p60.mp4 1920 1080 6 testsrc2 60
cargo run --example make_test_video -- ../test-media/degrade-anime-1080p.mp4 1920 1080 20 gradients
```

### Résultats de la phase 2 (Windows 11 build 26300, 1920×1080 à 60 Hz)

| Test natif | Mesure |
|---|---|
| Lecture 1080p30 | décodeur `d3d11va`, topologie `progman` |
| Boucle (vidéo de 8 s observée 18 s) | retour au début constaté, **0 image perdue** |
| Suspension manuelle | CPU du processus 0,33 % → 0,00 % ; mémoire privée 188 → 93 Mio ; fenêtre de rendu détruite |
| Reprise | position 5,53 s → 5,53 s |
| Verrouillage / veille (messages Windows simulés) | suspension puis reprise ; motifs cumulés respectés |
| Limite 30 i/s sur source 60 i/s | rendu mesuré 31,9 i/s, décodage matériel conservé |
| Accélération matérielle off/on | décodeur logiciel puis `d3d11va` à chaud |
| Qualité performance/qualité/équilibrée | lecteurs recréés, position conservée, aucune erreur |
| Nouvelle vidéo | démarre au début (régression corrigée) |

Le CPU mesuré est celui du processus MotionDesk ; le décodage matériel et la composition
s'exécutent sur le GPU et dans DWM, non comptés ici (tableau GPU prévu en phase 5).

### Résultats de la phase 5 (`cargo test --test auto_suspend -- --ignored --test-threads=1 --nocapture`)

| Scénario | Résultat |
|---|---|
| Fenêtre plein écran de test sur l'écran principal | pause en 338 ms (règle plein écran), reprise en 230 ms après fermeture ; CPU du processus 0,44 % → 0,00 % ; le lecteur reste prêt |
| Fenêtre agrandie | détection réelle constatée sur la fenêtre agrandie de l'éditeur de l'utilisateur (écran mis en pause « Maximized ») ; règle désactivable vérifiée |
| Jeu au premier plan (exécutable du test déclaré comme jeu) | suspension complète (lecteurs détruits), surveillance maintenue, reprise quand le jeu quitte le premier plan |
| Verrouillage avec la règle désactivée | lecture conservée |
| Mode étendu | un seul lecteur pour tous les écrans ; un fond par écran remplace le mode étendu |
| Identifiants d'écran | identifiant stable `\\?\DISPLAY#…` ; une ancienne clé `\\.\DISPLAY1` est reconnue et migrée au démarrage (constaté sur les données réelles) |
| Compteurs | CPU/RAM système et processus, compteurs GPU PDH lus sur la machine réelle |

Non vérifiables ici : débranchement/rebranchement physique d'un écran, passage réel sur batterie, jeu en plein
écran exclusif réel (seul le chemin « liste de jeux » a été déclenché).

## Manuels (Windows requis)

Outil autonome : `cd src-tauri && cargo run --example desktop_spike -- <video.mp4> [secondes]`.

| # | Scénario | Attendu | État phase 1 |
|---|---|---|---|
| 1 | Appliquer un MP4 | Vidéo derrière les icônes, barre des tâches au-dessus | ✅ vérifié (Win 11 build 26300, capture d'écran) |
| 2 | Clic droit sur le bureau pendant la lecture | Menu contextuel normal | ⏳ à faire par l'utilisateur |
| 3 | Sélection / double-clic / déplacement d'icônes | Fonctionnent normalement | ⏳ à faire (la fenêtre est `WS_DISABLED` + `HTTRANSPARENT`) |
| 4 | Démarrage | Son coupé | ✅ test natif |
| 8 | Verrouiller la session (Win+L) puis la déverrouiller | Fond statique pendant le verrouillage, reprise ensuite | ⏳ vrai verrouillage à confirmer (message simulé ✅) |
| 9 | Mise en veille réelle puis réveil | Reprise à la même position | ⏳ à faire |
| 5 | Activer le son dans l'interface | Son audible | ✅ propriété mpv vérifiée ; écoute à confirmer |
| 6 | Vidéo de 8 s observée 18 s | Boucle sans arrêt | ✅ test natif ; fluidité de la jonction à juger à l'œil |
| 7 | Glisser-déposer d'une vidéo sur l'Accueil | Le fond est appliqué | ⏳ à faire |
| 12 | `taskkill /f /im explorer.exe` puis attendre le retour d'Explorer | Le fond revient seul en ≤ 2 s, à la même position | ⏳ à faire (ferme les fenêtres d'Explorateur ouvertes) |
| 14 | Importer par l'interface puis appliquer | Miniature, métadonnées, fond appliqué | ✅ fait par l'utilisateur (journal du 30/11, 12:53) |
| 15 | Relancer l'application | Dernier fond réappliqué automatiquement | ✅ vérifié (journal : « restauration du fond … ») |
| 16 | Bibliothèque : recherche, favoris, tri, aperçu, suppression avec/sans fichier | Conformes | ⏳ à faire |
| 17 | Paramètres : dossier de stockage, copie à l'import, réinitialisation | Conformes et conservés après relance | ⏳ à faire |
| 13 | Fermer MotionDesk | Fond Windows statique restauré | ✅ vérifié (fenêtres retirées de la hiérarchie, état `idle`) |
| — | Windows 10 / Windows 11 ≤ 23H2 (topologie WorkerW) | Idem 1–3 | ⏳ non testé : aucune machine disponible |

Inspection de la hiérarchie : la fenêtre `MotionDeskRenderHost` doit apparaître sous `Progman`,
entre `SHELLDLL_DefView` et `WorkerW` (24H2+), ou dans le `WorkerW` top-level (anciennes versions).
