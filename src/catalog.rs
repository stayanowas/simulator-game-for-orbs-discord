//! Ce module construit la bibliothèque à partir du catalogue de Discord.
//! Orbs garde une copie sur le PC pour les recherches hors ligne et prépare
//! les fiches, les illustrations et les icônes des fenêtres de simulation.
use crate::store::write_json;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

const ENDPOINT: &str = "https://discord.com/api/v10/applications";
const APP_ICONS: &str = "https://cdn.discordapp.com/app-icons/";
const MAX_ICON_BYTES: u64 = 1024 * 1024;
const CACHE_FILE: &str = "discord_games_cache.json";
const CACHE_VERSION: u64 = 3;
const MAX_AGE: f64 = 7.0 * 24.0 * 3600.0;
const MAX_BYTES: usize = 128 * 1024 * 1024;
const USER_AGENT: &str = concat!("Orbs/", env!("CARGO_PKG_VERSION"), " (Windows)");

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("").trim()
}

/// Les anciens fichiers et l’API peuvent représenter le même identifiant
/// par un nombre ou par du texte. On les compare toujours sous forme de texte.
fn identifier(value: &Value) -> Option<String> {
    if let Some(number) = value.as_u64() {
        return Some(number.to_string());
    }
    let id = text(value);
    (!id.is_empty()).then(|| id.to_owned())
}

/// Pour la recherche, « Été » et « ete » deviennent identiques.
/// La fiche conserve le titre original avec sa casse et ses accents.
fn normalize(value: &str) -> String {
    value
        .trim()
        .nfkd()
        .filter(|&ch| canonical_combining_class(ch) == 0)
        .flat_map(char::to_lowercase)
        .collect()
}

/// Les cartes de quêtes omettent parfois les marques déposées ou emploient
/// une autre apostrophe. On garde les chiffres et les sous-titres du jeu.
pub(crate) fn title_key(value: &str) -> String {
    normalize(&value.replace(['™', '®'], "").replace('’', "'"))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// Extrait les informations utiles d’une application du catalogue.
/// Un jeu sans exécutable Windows reste disponible pour la Rich Presence.
fn parse_game(app: &Value) -> Option<Value> {
    let name = text(&app["name"]);
    if name.is_empty() {
        return None;
    }
    let executables: Vec<_> = list(&app["executables"])
        .filter(|exe| matches!(text(&exe["os"]), "" | "win32"))
        .filter_map(|exe| {
            let file = text(&exe["name"]);
            if file.is_empty() || file.starts_with('>') {
                return None;
            }
            Some((file, exe["is_launcher"] == true))
        })
        .collect();
    // On privilégie le jeu lui-même, puis un nom sans dossier.
    // Si plusieurs fichiers restent à égalité, le nom le plus court l’emporte.
    let preferred = executables
        .iter()
        .min_by_key(|(file, launcher)| {
            (*launcher, file.contains(['/', '\\']), file.chars().count())
        })
        .map(|&(file, _)| file);
    let mut files: Vec<_> = preferred.into_iter().collect();
    for (file, _) in executables {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    let aliases: Vec<_> = list(&app["aliases"])
        .map(text)
        .filter(|alias| !alias.is_empty())
        .collect();
    let steam = list(&app["third_party_skus"])
        .filter(|sku| sku["distributor"] == "steam")
        .find_map(|sku| identifier(&sku["id"]));
    Some(json!({
        "id": identifier(&app["id"]), "name": name, "aliases": aliases,
        "hook": app["hook"] == true, "executables": files,
        "preferred_executable": preferred, "has_executable": preferred.is_some(),
        "steam_id": steam, "icon": identifier(&app["icon_hash"])
    }))
}

fn icon_url(game: &Value, size: u16) -> Option<String> {
    let id = text(&game["id"]);
    let icon = text(&game["icon"]);
    if id.is_empty() || icon.is_empty() {
        return None;
    }
    Some(format!("{APP_ICONS}{id}/{icon}.png?size={size}"))
}

// Une configuration enregistrée peut contenir une adresse arbitraire.
// On vérifie le domaine de Discord et on garde seulement l’identifiant numérique
// et l’empreinte de l’image pour reconstruire l’adresse du téléchargement.
fn icon_path(url: &str) -> Option<&str> {
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A([0-9]{10,20}/(?:a_)?[0-9a-f]{32}\.png)(?:\?size=[0-9]{1,4})?\z").unwrap()
    });
    Some(
        PATH.captures(url.strip_prefix(APP_ICONS)?)?
            .get(1)?
            .as_str(),
    )
}

/// Contrôle la taille du fichier, les marques de début et de fin du PNG
/// et les dimensions avant de transmettre l’image à la fenêtre Windows.
fn read_icon(reader: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_ICON_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_ICON_BYTES
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || !bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    {
        return None;
    }
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    ((1..=512).contains(&width) && (1..=512).contains(&height)).then_some(bytes)
}

/// Cherche d’abord l’icône sur le disque. Si elle manque ou semble invalide,
/// Orbs demande une copie à Discord sans suivre de redirection.
pub fn session_icon(url: &str, data_dir: &Path) -> Option<Vec<u8>> {
    let path = icon_path(url)?;
    let dir = data_dir.join("icons");
    let cache = dir.join(path.replace('/', "-"));
    if let Some(bytes) = fs::File::open(&cache).ok().and_then(read_icon) {
        return Some(bytes);
    }

    let response = client_builder()
        .ok()?
        .redirects(0)
        .build()
        .get(&format!("{APP_ICONS}{path}?size=128"))
        .set("Accept", "image/png")
        .timeout(Duration::from_secs(5))
        .call()
        .ok()?;
    if response.status() != 200 || response.content_type() != "image/png" {
        return None;
    }
    let bytes = read_icon(response.into_reader())?;
    // Le fichier temporaire évite qu’une autre session lise une image incomplète.
    // Même si le cache est en lecture seule, l’image reste disponible en mémoire.
    let temp = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    if fs::create_dir_all(&dir).is_ok()
        && let Ok(mut file) = fs::File::create_new(&temp)
    {
        let written = file.write_all(&bytes);
        drop(file);
        if written.is_err() || fs::rename(&temp, &cache).is_err() {
            let _ = fs::remove_file(temp);
        }
    }
    Some(bytes)
}

/// Utilise les illustrations de Steam si le jeu a un identifiant Steam.
/// Sinon, la fiche reprend l’icône de Discord quand elle existe.
fn artwork(game: &Value, path: &str, fallback_size: u16) -> Option<String> {
    let steam = text(&game["steam_id"]);
    if steam.is_empty() {
        return icon_url(game, fallback_size);
    }
    Some(format!(
        "https://cdn.cloudflare.steamstatic.com/steam/apps/{steam}/{path}.jpg"
    ))
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// Lit le cache JSON au format v3, y compris les anciens fichiers avec une
/// marque UTF-8 initiale. Une copie de plus de sept jours reste utile hors ligne.
fn read_cache(path: &Path) -> Option<(Vec<Value>, bool)> {
    if fs::metadata(path).ok()?.len() > MAX_BYTES as u64 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let mut payload: Value =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()?;
    if payload["version"] != CACHE_VERSION {
        return None;
    }
    let fresh = payload["fetched_at"]
        .as_f64()
        .is_some_and(|at| now() - at <= MAX_AGE);
    let mut games = std::mem::take(payload["games"].as_array_mut()?);
    games.retain(|game| !text(&game["name"]).is_empty());
    (!games.is_empty()).then_some((games, fresh))
}

fn write_cache(dir: &Path, games: &mut Vec<Value>) -> io::Result<()> {
    let mut payload = json!({"version": CACHE_VERSION, "fetched_at": now(), "count": games.len()});
    // On déplace la liste dans le document JSON le temps de l’écriture,
    // puis on la récupère pour éviter de copier des milliers de fiches.
    payload["games"] = Value::Array(std::mem::take(games));
    let result = write_json(dir, CACHE_FILE, &payload);
    if let Value::Array(entries) = payload["games"].take() {
        *games = entries;
    }
    result
}

fn client_builder() -> Result<ureq::AgentBuilder, native_tls::Error> {
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(native_tls::TlsConnector::new()?))
        .user_agent(USER_AGENT))
}

/// Télécharge la liste des applications détectables par Discord.
/// La lecture par blocs permet de signaler la progression et de limiter
/// la taille reçue même si le serveur ne précise pas la taille totale.
fn download(progress: impl Fn(f64)) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let response = client_builder()?
        .build()
        .get(&format!("{ENDPOINT}/detectable"))
        .timeout(Duration::from_secs(60))
        .set("Accept", "application/json")
        .call()?;
    let total = response
        .header("Content-Length")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut reader = response.into_reader();
    let mut bytes = Vec::with_capacity(total.min(MAX_BYTES));
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        if bytes.len() + count > MAX_BYTES {
            return Err("Le catalogue téléchargé dépasse la taille maximale.".into());
        }
        bytes.extend_from_slice(&buffer[..count]);
        if total > 0 {
            progress((bytes.len() as f64 / total as f64).min(0.95));
        }
    }
    progress(0.97);
    let apps: Vec<Value> =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
    drop(bytes);
    let games: Vec<_> = apps
        .into_iter()
        .filter_map(|app| parse_game(&app))
        .collect();
    if games.is_empty() {
        return Err("La liste téléchargée est vide.".into());
    }
    Ok(games)
}

/// Conserve le titre, les alias et les noms de fichiers sous une forme prête à rechercher.
struct Entry {
    game: Value,
    name: String,
    searchable: String,
}

impl Entry {
    fn new(game: Value) -> Self {
        let name = normalize(text(&game["name"]));
        let mut searchable = name.clone();
        for value in list(&game["aliases"]).chain(list(&game["executables"])) {
            searchable.push(' ');
            searchable.push_str(&normalize(text(value)));
        }
        Self {
            game,
            name,
            searchable,
        }
    }

    /// Classe d’abord les titres exacts, puis les débuts de titre, les autres
    /// parties du titre et enfin les correspondances par alias ou exécutable.
    fn rank(&self, query: &str) -> (u8, &str) {
        let priority = if self.name == query {
            0
        } else if self.name.starts_with(query) {
            1
        } else if self.name.contains(query) {
            2
        } else {
            3
        };
        (priority, &self.name)
    }
}

#[derive(Default)]
struct Library {
    entries: Vec<Entry>,
    by_id: HashMap<String, usize>,
    loading: bool,
    progress: f64,
    source: Option<&'static str>,
    error: Option<String>,
}

impl Library {
    /// Associe chaque identifiant à une position dans la liste. Ouvrir une fiche
    /// ou retrouver un favori évite ainsi de parcourir tout le catalogue.
    fn build(games: Vec<Value>, source: &'static str) -> Self {
        let mut by_id = HashMap::with_capacity(games.len());
        let mut entries = Vec::with_capacity(games.len());
        for game in games {
            if let Some(id) = identifier(&game["id"]) {
                by_id.insert(id, entries.len());
            }
            entries.push(Entry::new(game));
        }
        Self {
            entries,
            by_id,
            progress: 1.0,
            source: Some(source),
            ..Self::default()
        }
    }

    fn lookup(&self, id: &str) -> Option<&Entry> {
        self.by_id.get(id).map(|&index| &self.entries[index])
    }
}

/// Les copies de ce gestionnaire partagent la bibliothèque en mémoire.
/// Un verrou protège les données pendant leur consultation et leur mise à jour.
#[derive(Clone)]
pub struct Catalog {
    data_dir: PathBuf,
    library: Arc<Mutex<Library>>,
    resolved: Arc<Mutex<HashMap<String, Value>>>,
}

impl Catalog {
    pub fn new(data_dir: PathBuf) -> Self {
        let catalog = Self {
            data_dir,
            library: Default::default(),
            resolved: Default::default(),
        };
        catalog.start(false);
        catalog
    }

    /// Lance le chargement en arrière-plan et évite les téléchargements simultanés
    /// si plusieurs demandes arrivent avant la fin du premier chargement.
    fn start(&self, force: bool) -> Value {
        let mut library = self.library.lock().unwrap();
        if library.loading {
            return json!({"ok": true, "already": true});
        }
        library.loading = true;
        library.error = None;
        library.progress = 0.0;
        drop(library);
        let catalog = self.clone();
        std::thread::spawn(move || catalog.load(force));
        json!({"ok": true})
    }

    /// Au démarrage, cherche une copie récente dans Orbs ou dans l’ancien
    /// dossier DiscordFakeGame. Un rafraîchissement manuel tente d’abord le réseau.
    fn load(&self, force: bool) {
        let cache_path = self.data_dir.join(CACHE_FILE);
        let cached = if force {
            None
        } else {
            read_cache(&cache_path).or_else(|| {
                let legacy = self
                    .data_dir
                    .parent()?
                    .join("DiscordFakeGame")
                    .join(CACHE_FILE);
                let (mut games, fresh) = read_cache(&legacy)?;
                if fresh && !cache_path.exists() {
                    let _ = write_cache(&self.data_dir, &mut games);
                }
                Some((games, fresh))
            })
        };
        if let Some((games, true)) = cached {
            let ready = Library::build(games, "cache");
            *self.library.lock().unwrap() = ready;
            return;
        }
        match download(|progress| self.library.lock().unwrap().progress = progress) {
            Ok(mut games) => {
                let error = write_cache(&self.data_dir, &mut games).err();
                let mut ready = Library::build(games, "api");
                ready.error = error.map(|err| format!("Échec de l’écriture du cache ({err})."));
                *self.library.lock().unwrap() = ready;
            }
            Err(error) => {
                // Une panne ne doit pas effacer une bibliothèque déjà ouverte.
                // Si la liste est vide, on tente de récupérer la copie du disque.
                let fallback = cached
                    .or_else(|| read_cache(&cache_path))
                    .map(|(games, _)| Library::build(games, "cache"));
                let mut library = self.library.lock().unwrap();
                if library.entries.is_empty()
                    && let Some(ready) = fallback
                {
                    *library = ready;
                }
                library.loading = false;
                let status = if library.entries.is_empty() {
                    "aucun cache local"
                } else {
                    "catalogue local utilisé"
                };
                library.error = Some(format!("Réseau indisponible ({error}), {status}."));
            }
        }
    }

    /// L’interface peut afficher les jeux en cache et signaler en même temps
    /// l’échec de la dernière mise à jour.
    pub fn state(&self) -> Value {
        let library = self.library.lock().unwrap();
        let state = if library.loading {
            "loading"
        } else if library.entries.is_empty() {
            "error"
        } else {
            "ready"
        };
        json!({
            "state": state, "count": library.entries.len(), "error": library.error,
            "source": library.source, "progress": library.progress
        })
    }

    pub fn refresh(&self) -> Value {
        self.start(true)
    }

    pub fn game(&self, id: &str) -> Option<Value> {
        self.library
            .lock()
            .unwrap()
            .lookup(id)
            .map(|entry| entry.game.clone())
    }

    /// Vérifie tous les titres en un parcours de la bibliothèque locale.
    /// Un nom officiel prime sur les alias. Un alias partagé reste ambigu.
    /// La liste ne contient ni identifiant de jeu ni chemin d’exécutable.
    pub(crate) fn exact_titles(&self, keys: &HashSet<String>) -> HashMap<String, String> {
        let mut matches = HashMap::new();
        let mut aliases = HashMap::new();
        if keys.is_empty() {
            return matches;
        }
        let library = self.library.lock().unwrap();
        for entry in &library.entries {
            let name = text(&entry.game["name"]);
            if name.is_empty() {
                continue;
            }
            let key = title_key(name);
            if keys.contains(&key) {
                matches.insert(key, name.to_owned());
            }
            for alias in list(&entry.game["aliases"]) {
                let key = title_key(text(alias));
                if keys.contains(&key) {
                    let hit = aliases.entry(key).or_insert(Some(name));
                    if *hit != Some(name) {
                        *hit = None;
                    }
                }
            }
        }
        for (key, name) in aliases {
            if let Some(name) = name {
                matches.entry(key).or_insert_with(|| name.to_owned());
            }
        }
        matches
    }

    /// Choisit l’icône de la simulation en donnant priorité à la fiche du catalogue,
    /// puis à l’adresse fournie par la configuration enregistrée.
    pub fn session_icon_url(&self, payload: &Value, game: Option<&Value>) -> Option<String> {
        let supplied = text(&payload["icon"]);
        let canonical = game.map(|item| text(&item["icon"])).unwrap_or("");
        for url in [canonical, supplied] {
            if let Some(path) = icon_path(url) {
                return Some(format!("{APP_ICONS}{path}?size=128"));
            }
        }
        // Pour un jeu identifié sans image, on garde le logo de secours d’Orbs.
        if game.is_some() {
            return None;
        }

        // Sans identifiant, le titre exact et le chemin complet permettent
        // de distinguer les jeux qui utilisent le même nom de fichier.
        let name = normalize(text(&payload["name"]));
        let exe = text(&payload["exe"]).replace('\\', "/");
        let basename = exe.rsplit('/').next().unwrap_or("");
        let library = self.library.lock().unwrap();
        let mut best = (false, 0, false);
        let mut selected = None;
        for entry in &library.entries {
            let title = !name.is_empty() && entry.name == name;
            let path_match = list(&entry.game["executables"])
                .map(|v| {
                    let file = text(v);
                    if file.eq_ignore_ascii_case(&exe) {
                        2
                    } else if file
                        .rsplit(['/', '\\'])
                        .next()
                        .is_some_and(|s| s.eq_ignore_ascii_case(basename))
                    {
                        1
                    } else {
                        0
                    }
                })
                .max()
                .unwrap_or(0);
            if !title && path_match == 0 {
                continue;
            }
            let preferred = text(&entry.game["preferred_executable"]).eq_ignore_ascii_case(&exe);
            let score = (title, path_match, preferred);
            if score > best {
                best = score;
                selected = Some(&entry.game);
            } else if score == best {
                // En cas d’égalité, on évite d’attribuer l’icône d’un autre jeu.
                selected = None;
            }
        }
        icon_url(selected?, 128).filter(|url| icon_path(url).is_some())
    }

    /// Réunit les données du catalogue et les favoris locaux dans une fiche pour l’interface.
    pub fn item(&self, game: &Value, favorites: &[String]) -> Value {
        let exe = &game["preferred_executable"];
        json!({
            "id": game["id"], "name": game["name"].as_str().unwrap_or("?"),
            "exe": exe, "hasExe": !text(exe).is_empty(), "steam": game["steam_id"],
            "icon": icon_url(game, 128), "portrait": artwork(game, "library_600x900", 256),
            "banner": artwork(game, "header", 512),
            "fav": favorites.iter().any(|id| id == text(&game["id"]))
        })
    }

    /// Actualise la fiche d’une activité récente tout en conservant ses options
    /// de lancement. L’historique suffit si le jeu a disparu du catalogue.
    fn recent(&self, library: &Library, snap: &Value, favorites: &[String]) -> Value {
        let id = text(&snap["id"]);
        let mut item = match library.lookup(id) {
            Some(entry) => self.item(&entry.game, favorites),
            None => json!({
                "id": snap["id"], "name": snap["name"].as_str().unwrap_or("?"),
                "exe": snap["exe"], "steam": snap["steam"], "icon": snap["icon"],
                "portrait": snap["portrait"], "banner": snap["banner"],
                "fav": favorites.iter().any(|fav| fav == id)
            }),
        };
        let method = snap["method"].as_str().unwrap_or("rpc");
        if method == "process" && !text(&snap["exe"]).is_empty() {
            item["exe"] = snap["exe"].clone();
        }
        item["hasExe"] = json!(!text(&item["exe"]).is_empty());
        item["method"] = json!(method);
        item["durationMinutes"] = json!(snap["durationMinutes"].as_u64().unwrap_or(0));
        item["stopAt"] = snap["stopAt"].clone();
        item["visibleWindow"] = json!(snap["visibleWindow"] == true);
        item
    }

    /// Filtre l’onglet choisi et renvoie seulement la page demandée.
    /// L’onglet Récents conserve l’ordre de l’historique et recherche par titre.
    pub fn search(&self, args: &[Value], favorites: &[String], recents: &[Value]) -> Value {
        let query = normalize(args.first().map(text).unwrap_or(""));
        let tab = args.get(1).map(text).unwrap_or("all");
        let offset = args.get(2).and_then(Value::as_u64).unwrap_or(0) as usize;
        let limit = args
            .get(3)
            .and_then(Value::as_i64)
            .filter(|&n| n != 0)
            .unwrap_or(60)
            .clamp(1, 120) as usize;
        let library = self.library.lock().unwrap();
        let page = |total: usize, items: Vec<Value>| json!({"items":items, "total":total, "hasMore":offset.saturating_add(limit) < total});
        if tab == "recents" {
            let matches: Vec<_> = recents
                .iter()
                .map(|snap| self.recent(&library, snap, favorites))
                .filter(|item| query.is_empty() || normalize(text(&item["name"])).contains(&query))
                .collect();
            return page(
                matches.len(),
                matches.into_iter().skip(offset).take(limit).collect(),
            );
        }
        let mut entries: Vec<_> = if tab == "favorites" {
            favorites
                .iter()
                .filter_map(|id| library.lookup(id))
                .collect()
        } else {
            library.entries.iter().collect()
        };
        if !query.is_empty() {
            entries.retain(|entry| entry.searchable.contains(&query));
        }
        if !query.is_empty() || tab == "favorites" {
            entries.sort_by(|a, b| a.rank(&query).cmp(&b.rank(&query)));
        }
        let items = entries
            .iter()
            .skip(offset)
            .take(limit)
            .map(|entry| self.item(&entry.game, favorites))
            .collect();
        page(entries.len(), items)
    }

    /// Retrouve le nom et les images à partir d’un identifiant d’application.
    /// Si le catalogue ne connaît pas cet identifiant, on consulte la fiche
    /// publique de Discord et on garde le résultat en mémoire pour les prochains appels.
    pub fn resolve(&self, id: &str) -> Value {
        let id = id.trim();
        let missing = json!({"ok": true, "found": false});
        if !(10..=20).contains(&id.len()) || !id.bytes().all(|ch| ch.is_ascii_digit()) {
            return missing;
        }
        if let Some(game) = self.game(id) {
            return json!({
                "ok": true, "found": true, "name": game["name"],
                "icon": icon_url(&game, 256), "banner": artwork(&game, "header", 512)
            });
        }
        if let Some(app) = self.resolved.lock().unwrap().get(id) {
            return app.clone();
        }
        let Ok(client) = client_builder() else {
            return missing;
        };
        let Some(app) = client
            .build()
            .get(&format!("{ENDPOINT}/{id}/public"))
            .timeout(Duration::from_secs(6))
            .call()
            .ok()
            .and_then(|response| response.into_json::<Value>().ok())
        else {
            return missing;
        };
        let icon = icon_url(&json!({"id": id, "icon": app["icon"]}), 256);
        let result = json!({
            "ok": true, "found": !text(&app["name"]).is_empty(),
            "name": app["name"], "icon": icon, "banner": icon
        });
        self.resolved
            .lock()
            .unwrap()
            .insert(id.to_owned(), result.clone());
        result
    }
}

#[cfg(test)]
pub(crate) fn test_catalog(games: Vec<Value>) -> Catalog {
    Catalog {
        data_dir: PathBuf::new(),
        library: Arc::new(Mutex::new(Library::build(games, "cache"))),
        resolved: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_icon_uses_canonical_artwork_and_cached_png_only() {
        let dir = std::env::temp_dir().join(format!("orbs-icons-{}", uuid::Uuid::new_v4()));
        let icons = dir.join("icons");
        fs::create_dir_all(&icons).unwrap();
        let path = "123456789012345678/0123456789abcdef0123456789abcdef.png";
        let png = include_bytes!("../web/assets/icon-256.png");
        fs::write(icons.join(path.replace('/', "-")), png).unwrap();
        let url = format!("{APP_ICONS}{path}?size=256");
        assert_eq!(session_icon(&url, &dir).as_deref(), Some(png.as_slice()));
        for invalid in [
            format!("https://example.org/{path}"),
            format!("{APP_ICONS}../{path}"),
            format!("{url}&redirect=1"),
            format!("{APP_ICONS}{path}/extra"),
        ] {
            assert!(icon_path(&invalid).is_none());
        }
        assert!(read_icon(&png[..48]).is_none());
        assert!(read_icon(io::repeat(0)).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn manual_icon_match_resolves_shared_executables_without_guessing() {
        let games = vec![
            json!({"id":"123456789012345678","icon":"0123456789abcdef0123456789abcdef",
                "name":"Été","executables":["game.exe","x64/unique.exe"]}),
            json!({"id":"223456789012345678","icon":"0123456789abcdef0123456789abcde0",
                "name":"Other","executables":["game.exe"]}),
        ];
        let expected = icon_url(&games[0], 128);
        let catalog = test_catalog(games);
        let mut payload = json!({"name":"Manual","exe":"game.exe"});
        assert_eq!(catalog.session_icon_url(&payload, None), None);
        payload["name"] = json!("ete");
        assert_eq!(catalog.session_icon_url(&payload, None), expected);
        payload["name"] = json!("Custom");
        payload["exe"] = json!(r"Bin\UNIQUE.EXE");
        assert_eq!(catalog.session_icon_url(&payload, None), expected);
        let known = catalog.item(&catalog.game("223456789012345678").unwrap(), &[]);
        payload["icon"] = json!(expected);
        assert_eq!(
            catalog.session_icon_url(&payload, Some(&known)).unwrap(),
            known["icon"]
        );
    }

    #[test]
    fn reads_legacy_bom_and_refreshes_timestamp_without_losing_games() {
        let dir = std::env::temp_dir().join(format!("orbs-catalog-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join(CACHE_FILE);
        let legacy = json!({"version":3, "fetched_at":1.0, "games":[{"name":"Été","id":"7"}]});
        fs::write(&file, format!("\u{feff}{legacy}")).unwrap();
        let (mut games, fresh) = read_cache(&file).unwrap();
        assert!(!fresh);
        write_cache(&dir, &mut games).unwrap();
        assert_eq!(games[0]["name"], "Été");
        assert_eq!(read_cache(&file), Some((games, true)));
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn windows_executables_and_artwork() {
        let game = parse_game(&json!({
            "id": 123456789012345678_u64, "name": " Jeu ", "icon_hash": "abc",
            "third_party_skus": [{"distributor":"steam","id":420}],
            "executables": [
                {"name":"go.exe","is_launcher":true}, {"name":">javaw.exe"},
                {"name":"unix","os":"linux"}, {"name":"bin/game.exe","os":"win32"},
                {"name":"bin/game.exe"}
            ]
        }))
        .unwrap();
        assert_eq!(game["id"], "123456789012345678");
        assert_eq!(game["executables"], json!(["bin/game.exe", "go.exe"]));
        assert_eq!(game["preferred_executable"], "bin/game.exe");
        assert!(
            artwork(&game, "header", 512)
                .unwrap()
                .ends_with("/420/header.jpg")
        );
    }

    #[test]
    fn search_ranking_pagination_and_recent_overrides() {
        let games = vec![
            json!({"id":"1","name":"Autre","aliases":["Été"],"preferred_executable":"jeu.exe"}),
            json!({"id":"2","name":"Été indien"}),
            json!({"id":"3","name":"ÉTÉ"}),
        ];
        let catalog = test_catalog(games);
        let result = catalog.search(&[json!("ete"), json!("all"), json!(1), json!(1)], &[], &[]);
        assert_eq!(result["total"], 3);
        assert_eq!(result["hasMore"], true);
        assert_eq!(result["items"][0]["id"], "2");
        let recent = json!({"id":"1","method":"process","exe":"alt.exe","durationMinutes":4});
        let items = catalog.search(&[json!(""), json!("recents")], &["1".into()], &[recent]);
        assert_eq!(items["items"][0]["exe"], "alt.exe");
        assert_eq!(items["items"][0]["fav"], true);
        assert_eq!(items["items"][0]["durationMinutes"], 4);
    }
}
