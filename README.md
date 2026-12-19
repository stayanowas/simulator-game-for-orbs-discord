# simulator-game-for-orbs (fait avec du Rust)

<img src="web/assets/icon-256.png" width="86" align="right" alt="Orbs">

**Orbs 3.3.3 · Windows x64** &nbsp; [Français](#français) · [English](#english)

[**Télécharger Orbs.exe**](https://github.com/stayanowas/simulator-game-for-orbs-discord/releases/latest/download/Orbs.exe) · [Dossier complet avec EXE et sources](https://github.com/stayanowas/simulator-game-for-orbs-discord/releases/latest/download/Orbs-complet-Windows-x64.zip) · [Toutes les versions](https://github.com/stayanowas/simulator-game-for-orbs-discord/releases)

## Français

Pour lancer Orbs, télécharge **Orbs.exe** et double-clique dessus. L’interface, le logo et les composants Rust sont intégrés au fichier. Le ZIP complet contient le même exécutable avec les sources, les ressources et les tests. Extrais le ZIP puis ouvre `Orbs\Orbs.exe`.

Orbs fonctionne sous Windows 10 et 11 x64 avec [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Si Windows indique que ce composant manque, installe la version Evergreen x64. La première synchronisation du catalogue nécessite Internet. Pour utiliser Rich Presence, ouvre l’application Discord pour Windows.

### Utilisation

- **Bibliothèque** · Recherche par nom, alias ou fichier exécutable. Ouvre la fiche d’un jeu pour l’ajouter aux favoris ou choisir un mode d’activité.
- **Rich Presence** · Personnalise les détails, l’état, l’image et le temps affiché. Orbs communique avec Discord via son canal IPC local. Une seule présence est active à la fois.
- **Processus** · Lance des sessions indépendantes, avec une fenêtre facultative. Arrête une session individuellement ou utilise **Tout arrêter**.
- **Fermeture automatique** · Dans la fiche du jeu ou le formulaire manuel, choisis **Fermer dans** (1 à 1 440 minutes) ou **Fermer à** (heure locale). Laisse 0 minute pour une durée illimitée. Si l’heure est déjà passée, la fermeture est prévue le lendemain.
- **Minuteur** · Sur la ligne d’une simulation en cours, clique sur **Minuteur**, choisis une durée ou une heure et clique sur **Programmer**. Le décompte démarre à la validation. Clique sur l’heure d’arrêt pour la modifier ou retirer le minuteur. Les autres simulations continuent.
- **Fenêtres de simulation** · Active « Afficher la petite fenêtre du processus ». Clique sur **—** pour la réduire et laisser la simulation active. Windows distingue les jeux par leur nom et leur icône dans la barre des tâches. Le logo Orbs sert de secours si l’icône du jeu est indisponible. **Arrêter** ou **×** ferme uniquement la session concernée.
- **Personnalisé** · Enregistre tes configurations et retrouve tes dernières activités dans **Récents**.
- **Diagnostic** · Consulte l’état de Discord, les canaux IPC, le catalogue et les détections récentes.
- **Quêtes Discord** · Ouvre **Découvrir → Quêtes** dans Discord pour Windows, puis **Quêtes Discord** dans Orbs. L’onglet affiche uniquement les noms des jeux reconnus dans les quêtes visibles, sans doublons. Clique sur **Rechercher et tout lancer** pour simuler les jeux trouvés avec un exécutable Windows. Les jeux introuvables ou déjà lancés sont ignorés. Pour voir d’autres cartes, fais défiler la page dans Discord puis clique sur **Actualiser** dans Orbs. Certaines cartes peuvent manquer si leur texte est masqué ou si Windows ne peut pas le lire.

### Données et fonctionnement

Orbs récupère les icônes du catalogue auprès de Discord et les conserve dans `%LOCALAPPDATA%\Orbs\icons`. Pour les presets et les sessions manuelles, Orbs recherche une correspondance dans le catalogue à partir du nom du jeu et de l’exécutable.

Cette édition reprend l’interface HTML, CSS et JavaScript de la [version Python 2.1.0](https://github.com/stayanowas/simulator-game-for-orbs/tree/d9e6e090037b2598ff51420476bae61919cf4940). Rust gère la fenêtre, les échanges avec Discord, le catalogue, les sessions et les fichiers de données. À ta demande, Orbs lit les libellés de la page Quêtes via les fonctions d’accessibilité de Windows. La fenêtre Discord peut rester derrière Orbs. Si tu la réduis dans la barre des tâches, rouvre-la avant d’actualiser.

Les réglages, favoris, presets, activités récentes et le cache restent dans `%LOCALAPPDATA%\Orbs`. Les fichiers JSON de la version Windows 2.1 sont compatibles. Le catalogue et les illustrations viennent de Discord et de Steam. Orbs utilise les informations de jeu des journaux locaux pour le diagnostic. Il ne demande aucun mot de passe ni jeton Discord.

En mode processus, le champ `.exe` définit le nom d’un petit programme Rust intégré à Orbs. Chaque session utilise un sous-dossier dédié de `%LOCALAPPDATA%\Orbs\sessions`. Le programme s’arrête à la fermeture d’Orbs. Le chemin doit être relatif, par exemple `win64/jeu.exe`.

### Compiler sur Windows

Installe [Rust stable pour Windows x64 MSVC](https://rustup.rs/) et les outils de génération Visual Studio avec la charge de travail « Développement Desktop en C++ » et le SDK Windows. Depuis la racine du projet, exécute les commandes suivantes.

```powershell
cargo test --release --locked
cargo build --release --locked
```

Le fichier obtenu est `target\release\Orbs.exe`. Le script `build.rs` compile le programme de session avec Rust et intègre l’icône Windows. Pour lancer les tests d’interface, utilise Node.js avec `node --test tests/frontend.test.cjs`.

## English

[**Download Orbs.exe**](https://github.com/stayanowas/simulator-game-for-orbs-discord/releases/latest/download/Orbs.exe) and double-click it on Windows 10 or 11 x64. The [full ZIP](https://github.com/stayanowas/simulator-game-for-orbs-discord/releases/latest/download/Orbs-complet-Windows-x64.zip) includes the same executable, source code, assets and tests. Extract it and open `Orbs\Orbs.exe`. The app uses the [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Internet access is needed for the initial catalogue download and artwork. Open the Discord desktop app to use Rich Presence.

Browse games, search by name or executable, save favourites and presets, and manage timed sessions. Rich Presence uses local Discord IPC. Process mode runs a small embedded Rust session program with an optional window. Each session has a separate directory and stops when Orbs closes. Set the duration to 0 for an unlimited session. Discord controls activity detection and quest progress.

In game details or the manual process form, choose **Stop in** (1 to 1,440 minutes) or **Stop at** (local time). A time that has already passed schedules the stop for tomorrow. For a running session, click **Timer**, select a duration or time and click **Set timer**. The countdown starts when you confirm. Click the stop time to change or remove the timer. Other sessions keep running.

Enable **Show the small process window** to identify each game by name and icon in the Windows taskbar. Use **—** to minimise a running session and **Stop** or **×** to end it. Orbs caches Discord game icons locally and uses its own logo when an icon is unavailable.

Open **Discover → Quests** in Discord for Windows, then **Discord Quests** in Orbs. The list shows each recognised game once. Click **Find and launch all** to simulate matching games with a Windows executable. Missing and running games are skipped. Scroll in Discord and click **Refresh** in Orbs to read other visible cards. Orbs reads the text available through Windows accessibility. Discord can stay behind Orbs. If you minimize it, restore its window before refreshing.

Settings, favourites, presets, history and the catalogue cache use the existing Windows 2.1 JSON formats in `%LOCALAPPDATA%\Orbs`. Diagnostics extract recent game detections from local Discord logs. Orbs does not require Discord credentials.

To build from source, install stable Rust x64 MSVC, Visual Studio C++ Build Tools and the Windows SDK. Run `cargo build --release --locked` from the project root and open `target\release\Orbs.exe`. Run `cargo test --release --locked` and `node --test tests/frontend.test.cjs` for the Rust and interface tests.

## Licence / License

[PolyForm Noncommercial 1.0.0](LICENSE) · [Projet original / Original project](https://github.com/stayanowas/simulator-game-for-orbs)

Orbs est un projet indépendant de Discord. Les dépendances tierces conservent leurs licences respectives.

Orbs is independent of Discord. Third-party dependencies retain their respective licences.
