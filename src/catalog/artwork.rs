//! Illustrations du catalogue et cache des icônes de la barre des tâches.
use super::{source, text};
use crate::store::replace_file;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

const CDN: &str = "https://cdn.discordapp.com/app-icons/";
const MAX_PNG_BYTES: u64 = 1024 * 1024;

pub(super) fn icon(game: &Value, size: u16) -> Option<String> {
    let id = text(&game["id"]);
    let key = text(&game["icon"]);
    if id.is_empty() || key.is_empty() {
        return None;
    }
    Some(format!("{CDN}{id}/{key}.png?size={size}"))
}

fn cover(game: &Value, kind: &str, fallback_size: u16) -> Option<String> {
    let steam = text(&game["steam_id"]);
    if steam.is_empty() || !steam.bytes().all(|b| b.is_ascii_digit()) {
        return icon(game, fallback_size);
    }
    Some(format!(
        "https://cdn.cloudflare.steamstatic.com/steam/apps/{steam}/{kind}.jpg"
    ))
}

pub(super) fn summary(game: &Value) -> Value {
    json!({
        "ok": true, "found": !text(&game["name"]).is_empty(),
        "name": game["name"], "icon": icon(game, 256),
        "banner": cover(game, "header", 512)
    })
}

pub(super) fn card(game: &Value, favorites: &[String]) -> Value {
    let exe = text(&game["preferred_executable"]);
    json!({
        "id": game["id"], "name": game["name"].as_str().unwrap_or("?"),
        "exe": game["preferred_executable"], "hasExe": !exe.is_empty(),
        "steam": game["steam_id"], "icon": icon(game, 128),
        "portrait": cover(game,"library_600x900",256), "banner": cover(game,"header",512),
        "fav": favorites.iter().any(|key| key == text(&game["id"]))
    })
}

/// Ne pas envoyer l’adresse d’un préréglage directement au client HTTP.
/// L’hôte, la taille et l’extension restent imposés par Orbs.
pub(super) fn icon_key(url: &str) -> Option<&str> {
    let suffix = url.strip_prefix(CDN)?;
    let relative = match suffix.split_once('?') {
        None => suffix,
        Some((path, query)) => {
            let size = query.strip_prefix("size=")?;
            if !(1..=4).contains(&size.len()) || !size.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            path
        }
    };
    let (id, name) = relative.strip_suffix(".png")?.split_once('/')?;
    let hash = name.strip_prefix("a_").unwrap_or(name);
    let valid = source::valid_id(id)
        && hash.len() == 32
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    valid.then_some(relative)
}

pub(super) fn canonical(url: &str) -> Option<String> {
    Some(format!("{CDN}{}?size=128", icon_key(url)?))
}

/// Le décodeur Windows ne reçoit que des images PNG de dimensions bornées.
pub(super) fn read_png(input: impl Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(MAX_PNG_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_PNG_BYTES
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || !bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    {
        return None;
    }
    for field in bytes.get(16..24)?.as_chunks::<4>().0 {
        let size = u32::from_be_bytes(*field);
        if !(1..=512).contains(&size) {
            return None;
        }
    }
    Some(bytes)
}

/// Une icône déjà en cache est utilisable hors connexion. Si une nouvelle
/// icône ne peut pas être enregistrée, l’afficher tout de même cette fois.
pub fn session_icon(url: &str, data_dir: &Path) -> Option<Vec<u8>> {
    let key = icon_key(url)?;
    let name = key.replace('/', "-");
    let dir = data_dir.join("icons");
    if let Some(data) = File::open(dir.join(&name)).ok().and_then(read_png) {
        return Some(data);
    }
    let response = source::fetch(&format!("{CDN}{key}?size=128"), "image/png", 5).ok()?;
    if response.content_type() != "image/png" {
        return None;
    }
    let bytes = read_png(response.into_reader())?;
    let _ = replace_file(&dir, &name, |file| file.write_all(&bytes));
    Some(bytes)
}
