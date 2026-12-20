//! Entrées du catalogue. Les fichiers v3 et les réponses HTTP fournissent
//! la même représentation une fois les données de Discord converties.
use super::{artwork, strings, text};
use crate::store::{decode, identifier, save_json};
use serde::Serialize;
use serde_json::{Value, json};
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const API: &str = "https://discord.com/api/v10/applications";
const CLIENT: &str = concat!("Orbs/", env!("CARGO_PKG_VERSION"), " (Windows)");
const LIMIT: usize = 128 * 1024 * 1024;
const VERSION: u64 = 3;
const LIFETIME: f64 = 7.0 * 24.0 * 3600.0;
pub(super) const FILE: &str = "discord_games_cache.json";
type Failure = Box<dyn std::error::Error>;

pub(super) fn valid_id(id: &str) -> bool {
    (10..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

fn timestamp() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub(super) fn fetch(url: &str, accept: &str, seconds: u64) -> Result<ureq::Response, Failure> {
    let tls = native_tls::TlsConnector::new()?;
    let client = ureq::AgentBuilder::new()
        .user_agent(CLIENT)
        .redirects(0)
        .tls_connector(Arc::new(tls))
        .build();
    let response = client
        .get(url)
        .set("Accept", accept)
        .timeout(Duration::from_secs(seconds))
        .call()?;
    if response.status() != 200 {
        return Err(format!("Réponse HTTP inattendue ({})", response.status()).into());
    }
    Ok(response)
}

/// La taille annoncée est facultative et peut concerner un flux compressé.
/// Borner aussi le nombre d’octets effectivement lus avant de décoder le JSON.
pub(super) fn read_json(
    input: impl Read,
    max: usize,
    expected: Option<usize>,
    progress: impl Fn(f64),
) -> Result<Value, Failure> {
    let mut bytes = Vec::with_capacity(expected.unwrap_or_default().min(max));
    let mut stream = input.take(max as u64 + 1);
    let mut buffer = vec![0u8; 128 * 1024];
    loop {
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if n > max - bytes.len() {
            return Err("La réponse dépasse la taille maximale autorisée.".into());
        }
        bytes.extend_from_slice(&buffer[..n]);
        if let Some(size) = expected.filter(|&n| n > 0) {
            progress((bytes.len() as f64 / size as f64).min(0.95));
        }
    }
    progress(0.97);
    Ok(decode(&bytes)?)
}

pub(super) struct Snapshot {
    pub games: Vec<Value>,
    pub fresh: bool,
}

impl Snapshot {
    pub fn read(dir: &Path) -> Option<Self> {
        let file = std::fs::File::open(dir.join(FILE)).ok()?;
        let size = file.metadata().ok()?.len();
        if size > LIMIT as u64 {
            return None;
        }
        let mut data = read_json(file, LIMIT, Some(size as usize), |_| {}).ok()?;
        if data["version"] != VERSION {
            return None;
        }
        let fresh = data["fetched_at"]
            .as_f64()
            .is_some_and(|at| (0.0..=LIFETIME).contains(&(timestamp() - at)));
        let Value::Array(mut games) = data.get_mut("games")?.take() else {
            return None;
        };
        games.retain(|game| !text(&game["name"]).is_empty());
        (!games.is_empty()).then_some(Self { games, fresh })
    }

    /// Une ancienne installation peut avoir placé le cache dans le dossier
    /// voisin. L’ouvrir en lecture seule et ne jamais écraser un fichier existant.
    pub fn discover(dir: &Path) -> Option<Self> {
        if let Some(snapshot) = Self::read(dir) {
            return Some(snapshot);
        }
        let previous = Self::read(&dir.parent()?.join("DiscordFakeGame"))?;
        if previous.fresh && !dir.join(FILE).exists() {
            let _ = write_cache(dir, &previous.games);
        }
        Some(previous)
    }
}

/// Sérialiser une vue empruntée du catalogue. Les fiches restent disponibles
/// pour construire l’index même si le dossier n’est pas accessible en écriture.
pub(super) fn write_cache(dir: &Path, games: &[Value]) -> io::Result<()> {
    #[derive(Serialize)]
    struct Payload<'a> {
        version: u64,
        fetched_at: f64,
        count: usize,
        games: &'a [Value],
    }
    let payload = Payload {
        version: VERSION,
        fetched_at: timestamp(),
        count: games.len(),
        games,
    };
    save_json(dir, FILE, &payload)
}

/// Repérer d’abord le véritable programme Windows, puis à priorité égale
/// le fichier sans dossier et enfin le nom le plus court.
fn executable_names(app: &Value) -> Vec<&str> {
    let Some(entries) = app["executables"].as_array() else {
        return Vec::new();
    };
    let mut best = None;
    let mut files = Vec::new();
    for entry in entries {
        let name = text(&entry["name"]);
        if !matches!(text(&entry["os"]), "" | "win32") || name.is_empty() || name.starts_with('>') {
            continue;
        }
        let priority = (
            entry["is_launcher"] == true,
            name.contains(['/', '\\']),
            name.chars().count(),
        );
        if best.as_ref().is_none_or(|(score, _)| priority < *score) {
            best = Some((priority, name));
        }
        if !files.contains(&name) {
            files.push(name);
        }
    }
    if let Some((_, preferred)) = best
        && let Some(index) = files.iter().position(|&entry| entry == preferred)
    {
        files[..=index].rotate_right(1);
    }
    files
}

pub(super) fn parse_game(app: &Value) -> Option<Value> {
    let name = text(&app["name"]);
    if name.is_empty() {
        return None;
    }
    let files = executable_names(app);
    let steam = app["third_party_skus"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["distributor"] == "steam")
        .find_map(|row| identifier(&row["id"]));
    Some(json!({
        "name": name, "id": identifier(&app["id"]),
        "aliases": strings(&app["aliases"]).collect::<Vec<_>>(),
        "icon": identifier(&app["icon_hash"]), "steam_id": steam,
        "hook": app["hook"] == true, "executables": files,
        "has_executable": !files.is_empty(), "preferred_executable": files.first()
    }))
}

pub(super) fn download(progress: impl Fn(f64)) -> Result<Vec<Value>, Failure> {
    let response = fetch(&format!("{API}/detectable"), "application/json", 60)?;
    let size = response
        .header("Content-Length")
        .and_then(|s| s.parse().ok());
    let Value::Array(entries) = read_json(response.into_reader(), LIMIT, size, progress)? else {
        return Err("Format du catalogue inattendu.".into());
    };
    let games: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| parse_game(&entry))
        .collect();
    if games.is_empty() {
        return Err("La liste téléchargée est vide.".into());
    }
    Ok(games)
}

pub(super) fn public_app(id: &str) -> Option<Value> {
    if !valid_id(id) {
        return None;
    }
    let response = fetch(&format!("{API}/{id}/public"), "application/json", 6).ok()?;
    let mut data = read_json(response.into_reader(), 1024 * 1024, None, |_| {}).ok()?;
    if !data.is_object() {
        return None;
    }
    data["id"] = json!(id);
    let icon = artwork::icon(&data, 256);
    Some(json!({
        "ok": true, "found": !text(&data["name"]).is_empty(),
        "name": data["name"], "icon": icon, "banner": icon
    }))
}
