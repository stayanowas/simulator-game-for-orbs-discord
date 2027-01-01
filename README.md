# Orbs 5.1.1

La croix et Alt+F4 masquent Orbs près de l’horloge. Clique sur son icône pour le rouvrir ou fais un clic droit pour quitter. Désactive « Réduire près de l’horloge à la fermeture » dans Réglages pour fermer directement.

### Mises à jour depuis Orbs

La v5.0.0 ne contient pas le gestionnaire de mises à jour. Pour passer à la v5.1, ferme Orbs et lance le nouvel exécutable depuis un dossier où ton compte peut écrire. Les liens GitHub de cette page pointent vers la dernière version publique, qui peut différer des sources de cette branche.

Dans **Réglages → Mises à jour**, sélectionne Stable ou Beta. Orbs consulte les versions publiques au démarrage puis toutes les six heures. Tu peux désactiver ce contrôle ou le lancer manuellement. Le canal Beta inclut les préversions. Revenir au canal Stable ne rétrograde pas l’application.

Quand une nouvelle version apparaît, choisis **Télécharger** puis **Installer et redémarrer**. Termine tes sessions avant le redémarrage. Orbs vérifie la taille et le SHA-256 fournis par GitHub pour Orbs.exe. Une copie de secours reste à côté du programme. Si le nouveau processus quitte avant de confirmer l’ouverture de son interface ou ne confirme pas dans les 40 secondes, Orbs tente de restaurer la copie précédente. Cette protection ne couvre pas les pannes ultérieures.

Pour diffuser les prochaines versions, augmente la version Cargo, publie un tag de type v5.2.0 ou v5.2.0-beta.1 et joins Orbs.exe à la release GitHub correspondante. Coche la case préversion pour une bêta.

### Recherche Steam

Clique sur le badge **aucun exe · Steam** d’une carte ou sur **Chercher sur Steam** dans sa fiche. Orbs utilise le numéro Steam du jeu si disponible. Sinon, il propose les titres trouvés. Choisis ensuite l’exécutable si plusieurs sont proposés. Le formulaire ne démarre rien automatiquement.


Pour compiler Orbs v5 sur Windows x64, utilise `cargo build --release --locked` et ouvre `target/release/Orbs.exe`.

Dans **Réglages**, le mode léger réduit les mises à jour et suspend les illustrations, les effets et les oreilles. Les dix langues et les deux couleurs du thème se règlent sous **Apparence**. Laisse un peu de place au-dessus et sur les côtés pour voir les oreilles et les moustaches animées. L’option **Animations réduites** les garde fixes. Les bords et les angles permettent de redimensionner la fenêtre.

Quand la bibliothèque ne trouve rien, **Chercher sur Steam** transmet la recherche à la boutique Steam. Après sélection, Orbs demande les métadonnées publiques de cet identifiant à SteamCMD.net. Le formulaire reste modifiable et aucun fichier de jeu n’est téléchargé.


<img src="web/assets/icon-256.png" width="88" align="right" alt="Logo Orbs">

**Discord Activity Studio pour Windows x64**

[**Télécharger Orbs.exe**](https://github.com/stayanowas/simulator-game-for-orbs-discord/releases/latest/download/Orbs.exe) · [Dossier complet avec EXE et sources](https://github.com/stayanowas/simulator-game-for-orbs-discord/releases/latest/download/Orbs-complet-Windows-x64.zip) · [Toutes les versions](https://github.com/stayanowas/simulator-game-for-orbs-discord/releases)

[**Rejoindre le serveur Discord d’Orbs**](https://discord.gg/FRFcvUtjAu)

[Français](#français) · [English](#english) · [Guide du code](#guide-du-code)

## Français

Pour ouvrir l’application, double-clique sur **Orbs.exe**. Si tu as téléchargé le dossier complet, extrais d’abord le ZIP et ouvre **Orbs\Orbs.exe**. Tu peux aussi garder seulement l’exécutable. Windows doit disposer de [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/).

### Passer à la version 5

Ferme l’ancienne fenêtre avant d’ouvrir la nouvelle. Les favoris, préréglages, activités récentes et préférences sont relus dans le même profil Windows. Aucun transfert manuel n’est nécessaire. Si le démarrage automatique vise un ancien exécutable déplacé, désactive puis réactive cette option dans les réglages de la nouvelle copie.

### Utilisation

**Petite fenêtre et statut Discord**

Sur un profil neuf, la petite fenêtre de simulation s’ouvre par défaut. Si tu as déjà utilisé Orbs, vérifie **Réglages → Fenêtre du faux processus** et relance la session. Le réglage s’applique aux prochains lancements. Tu peux aussi cocher la case dans la fiche d’un jeu pour une seule session. Un préréglage personnalisé conserve son propre choix.

La fenêtre confirme une session Windows locale. Pour envoyer un statut au client Discord pour Windows, choisis **Afficher sur Discord** sur la fiche du jeu. Depuis une session de la bibliothèque, le bouton **Présence Discord** ouvre la même commande. Tu peux arrêter cette présence séparément depuis l’accueil. Le lancement d’une simulation ne remplace plus un statut actif. La visibilité du statut dépend aussi des paramètres de partage dans Discord.

- **Fond d’écran**. Dans **Réglages → Apparence**, clique sur **Parcourir…**. L’image remplit la fenêtre et reste enregistrée dans le profil WebView2 de ce PC. Tu peux déplacer le fichier original ensuite. Utilise **Remplacer** pour changer d’image ou **Retirer** pour revenir au thème par défaut. Limites pour les PNG : 32 Mo et 40 mégapixels. Pour les JPEG et WebP : 16 Mo et 24 mégapixels.
- **Bibliothèque**. Utilise Ctrl + K pour rechercher un nom, un alias ou un exécutable. Ouvre la fiche d’un jeu pour l’ajouter aux favoris ou choisir un mode d’activité. La première synchronisation nécessite Internet. Un catalogue déjà téléchargé reste disponible pendant les mises à jour.
- **Rich Presence**. Ouvre Discord pour Windows. Orbs peut afficher une activité à la fois sur ton profil via le canal local de Discord. Les détails et l’image dépendent des paramètres de l’application Discord sélectionnée.
- **Sessions**. Le mode processus utilise le petit programme Rust intégré dans Orbs. Chaque simulation possède sa propre fenêtre facultative et peut être fermée séparément. La réduction conserve la session active. Si l’icône du jeu est indisponible, la fenêtre garde le logo Orbs.
- **Minuteur**. Choisis une durée de 1 à 1 440 minutes ou une heure locale. Une durée de zéro désactive l’arrêt automatique. Une heure passée désigne sa prochaine occurrence. Clique sur le minuteur d’une session pour le modifier.
- **Personnalisé**. Sauvegarde une configuration pour la réutiliser. Fermer Orbs arrête les sessions locales et la présence gérées par cette fenêtre.
- **Quêtes Discord**. Dans Discord pour Windows, ouvre **Découvrir → Quêtes** sans réduire la fenêtre. Elle peut rester derrière Orbs. Ouvre ensuite **Quêtes Discord**. Fais défiler les cartes dans Discord puis clique sur **Actualiser**. Cette liste en lecture seule affiche les noms reconnus, une seule fois par jeu. Les expériences Roblox sont regroupées sous **Roblox**. Certaines cartes ne fournissent aucun texte accessible. Cette page ne lance rien et ne change aucune progression.
- **Diagnostic**. Vérifie la connexion, les canaux locaux et l’état du catalogue. Le rapport peut contenir des noms de jeux. Relis-le avant de le partager.

### Données

Orbs conserve les données de chaque utilisateur dans `%LOCALAPPDATA%\Orbs`. Les fichiers `settings.json`, `favorites.json`, `recents.json` et `presets.json` correspondent aux réglages, favoris, activités récentes et préréglages. **Réglages → Effacer l’historique** vide les activités récentes uniquement. Les images, le catalogue, les données WebView2 et les fichiers temporaires de session se trouvent dans le même profil. Le programme construit à partir des sources ne contient aucun de ces fichiers personnels.

La bibliothèque utilise les données de Discord et des illustrations Discord ou Steam. Le diagnostic peut lire les dernières détections de jeux dans le journal local de Discord. Le lecteur de quêtes utilise les fonctions d’accessibilité de Windows à la demande. Orbs ne demande ni mot de passe ni jeton Discord.

## Guide du code

| Dossier ou fichier | Rôle |
| --- | --- |
| `src/main.rs`, `src/desktop/` | Fenêtre Windows, navigation locale, ressources et échanges avec WebView2 |
| `src/protocol.rs`, `src/app/` | Commandes, états, sessions et diagnostic |
| `src/store/` | Lecture et écriture des préférences et des listes personnelles |
| `src/catalog/` | Import, cache, index de recherche, images et correspondance des titres |
| `src/rpc/` | Présence Discord et détection du client Windows |
| `src/quests/` | Lecture des cartes visibles, analyse des consignes et tests français et anglais |
| `src/process/`, `session/` | Gestion des minuteurs, durée de vie des sessions et petite fenêtre native |
| `web/views/`, `web/css/`, `web/js/` | Pages, thème et comportement de chaque écran |
| `build.rs`, `build/` | Assemblage des ressources et compilation du programme de session |

Les fichiers Rust portant le même nom que les dossiers, comme `src/catalog.rs`, sont les points d’entrée de ces modules. Pour suivre un bouton, repère son appel à `api` dans `web/js`, puis cherche la commande dans `src/protocol.rs` et `src/app.rs`.

### Compilation

Sous Windows x64, utilise Rust stable avec la cible MSVC, les outils de génération Visual Studio pour C++ et le SDK Windows. Depuis la racine du dossier, exécute les commandes suivantes.

```powershell
cargo fmt --all -- --check
rustfmt --edition 2024 --check session/main.rs
cargo clippy --release --all-targets --locked -- -D warnings
cargo test --release --locked
cargo build --release --locked
```

Le résultat se trouve dans `target\release\Orbs.exe`. Le code HTML et CSS est assemblé à la compilation. Les modules JavaScript sont intégrés dans le fichier final. Pour les tests de l’interface, utilise Node.js 24 et `node --test tests/frontend.test.cjs`. Node.js est inutile pour lancer Orbs.

## English

Extract the archive and open **Orbs.exe** or use the standalone executable. Orbs requires Windows x64 and Microsoft Edge WebView2 Runtime. It reads existing preferences from the same Windows profile as version 3. Close the older copy before opening this one. The first catalogue download requires an internet connection.

New profiles show the session window by default. Existing profiles keep their saved setting. To change it, open **Settings → Fake process window** and restart the session. A local session does not publish or clear a Discord status. Select **Show on Discord** on the game details page to request a presence explicitly and stop it separately from Home.

Use the library to search by name, alias or executable. Discord Rich Presence needs the Discord desktop app. Local simulations have individual timers and optional windows. To read quest names, keep **Discover → Quests** open in Discord without minimizing it, then use **Discord Quests → Refresh** in Orbs. This read-only view groups Roblox experiences together, never launches a game and never updates quest progress.

In **Settings → Appearance**, choose an optional PNG, JPEG or WebP background. It is stored locally in the WebView2 profile. Select **Remove** to restore the default theme.

## Licence

[PolyForm Noncommercial 1.0.0](LICENSE).
