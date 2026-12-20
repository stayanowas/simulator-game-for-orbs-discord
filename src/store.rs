//! Données personnelles dans le profil Windows courant. Le dossier contient
//! une liste par usage. Vider les activités récentes ne touche donc jamais
//! aux favoris ni aux configurations enregistrées.

mod files;
mod preset;
mod settings;
#[cfg(test)]
mod tests;

use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

pub(crate) use files::{decode, replace_file, save_json};
pub use settings::startup_enabled;

const SETTINGS: &str = "settings.json";
const FAVORITES: &str = "favorites.json";
const PRESETS: &str = "presets.json";
const HISTORY: &str = "recents.json";
const HISTORY_SIZE: usize = 24;

pub struct Store {
    dir: PathBuf,
    pub settings: Value,
    pub favorites: Vec<String>,
    pub recents: Vec<Value>,
    pub presets: Vec<Value>,
}

/// Les identifiants dépassent parfois la précision des nombres de JavaScript.
/// Convertir aussi les nombres des anciens fichiers avant de les lui envoyer.
pub(crate) fn identifier(raw: &Value) -> Option<String> {
    if let Some(id) = raw.as_u64() {
        return Some(id.to_string());
    }
    let id = raw.as_str()?.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

pub(crate) fn write_json(dir: &Path, name: &str, data: &Value) -> io::Result<()> {
    save_json(dir, name, data)
}

fn list(dir: &Path, file: &str) -> std::vec::IntoIter<Value> {
    match files::load(dir, file) {
        Value::Array(values) => values.into_iter(),
        _ => Vec::new().into_iter(),
    }
}

fn record(mut data: Value) -> Option<Value> {
    data["id"] = Value::String(identifier(&data["id"])?);
    if let Some(app) = identifier(&data["appId"]) {
        data["appId"] = Value::String(app);
    }
    Some(data)
}

fn failed(message: &str) -> Value {
    json!({ "ok": false, "code": "save_failed", "message": message })
}

/// Appliquer au modèle affiché uniquement ce que le disque a accepté.
fn commit<T: Serialize>(dir: &Path, file: &str, current: &mut T, next: T) -> io::Result<()> {
    save_json(dir, file, &next)?;
    *current = next;
    Ok(())
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        let mut unique = HashSet::new();
        let favorites = list(&dir, FAVORITES)
            .filter_map(|raw| identifier(&raw))
            .filter(|id| unique.insert(id.clone()))
            .collect();
        Self {
            settings: settings::patch(settings::defaults(), &files::load(&dir, SETTINGS)),
            recents: list(&dir, HISTORY)
                .filter_map(record)
                .take(HISTORY_SIZE)
                .collect(),
            presets: list(&dir, PRESETS).filter_map(record).collect(),
            favorites,
            dir,
        }
    }

    pub fn toggle_favorite(&mut self, id: &str) -> Value {
        let id = id.trim();
        if id.is_empty() {
            return json!({"ok":false});
        }
        let mut next = self.favorites.clone();
        let add = !next.iter().any(|entry| entry == id);
        if add {
            next.insert(0, id.to_owned());
        } else {
            next.retain(|entry| entry != id);
        }
        if commit(&self.dir, FAVORITES, &mut self.favorites, next).is_err() {
            return failed("Impossible d’enregistrer les favoris.");
        }
        json!({"ok":true, "fav":add, "count":self.favorites.len()})
    }

    /// Une activité relancée reprend la première place, sans doublon.
    pub fn remember(&mut self, snapshot: &Value) -> bool {
        let Some(latest) = record(snapshot.clone()) else {
            return false;
        };
        let next = std::iter::once(&latest)
            .chain(self.recents.iter().filter(|old| old["id"] != latest["id"]))
            .take(HISTORY_SIZE)
            .cloned()
            .collect();
        commit(&self.dir, HISTORY, &mut self.recents, next).is_ok()
    }

    pub fn clear_history(&mut self) -> Value {
        match commit(&self.dir, HISTORY, &mut self.recents, Vec::new()) {
            Ok(()) => json!({"ok":true}),
            Err(_) => failed("Impossible d’effacer l’historique."),
        }
    }

    pub fn save_preset(&mut self, payload: &Value) -> Value {
        let window = self.settings["show_fake_window"] == true;
        let preset = match preset::build(payload, window) {
            Ok(preset) => preset,
            Err(response) => return response,
        };
        self.update_presets(&preset["id"], Some(&preset))
    }

    pub fn delete_preset(&mut self, id: &str) -> Value {
        self.update_presets(&json!(id), None)
    }

    /// Le nom sert à l’affichage. Seul l’identifiant détermine quelle
    /// configuration remplacer, même si plusieurs portent le même nom.
    fn update_presets(&mut self, id: &Value, replacement: Option<&Value>) -> Value {
        let next = replacement
            .into_iter()
            .chain(self.presets.iter().filter(|row| row["id"] != *id))
            .cloned()
            .collect();
        if commit(&self.dir, PRESETS, &mut self.presets, next).is_err() {
            return failed("Impossible de mettre à jour les préréglages.");
        }
        let mut response = json!({"ok":true, "presets":self.presets});
        if let Some(item) = replacement {
            response["preset"] = item.clone();
        }
        response
    }

    pub fn save_settings(&mut self, patch: &Value) -> Value {
        self.apply_settings(patch, settings::set_startup, startup_enabled)
    }

    /// Seule une demande explicite peut modifier le démarrage automatique.
    /// Les opérations Windows restent séparées pour tester un refus d’accès
    /// sans jamais toucher au registre de la personne qui lance les tests.
    fn apply_settings(
        &mut self,
        patch: &Value,
        set_startup: impl FnOnce(bool) -> io::Result<()>,
        startup: impl FnOnce() -> bool,
    ) -> Value {
        let next = settings::patch(self.settings.clone(), patch);
        if write_json(&self.dir, SETTINGS, &next).is_err() {
            return failed("Impossible d’enregistrer les réglages.");
        }
        if let Some(enabled) = patch["start_with_windows"].as_bool()
            && set_startup(enabled).is_err()
        {
            if write_json(&self.dir, SETTINGS, &self.settings).is_err() {
                self.settings = next;
                return failed(
                    "Windows a refusé le changement de démarrage et le fichier de réglages n’a pas pu être rétabli.",
                );
            }
            return failed("Impossible de modifier le démarrage avec Windows.");
        }
        self.settings = next;
        json!({"ok":true, "settings":self.settings, "startup":startup()})
    }

    pub fn save_window_size(&mut self, width: i64, height: i64) -> Value {
        let mut next = self.settings.clone();
        next["window"] = json!({
            "width": width.clamp(960, i64::from(i32::MAX)),
            "height": height.clamp(640, i64::from(i32::MAX))
        });
        match commit(&self.dir, SETTINGS, &mut self.settings, next) {
            Ok(()) => json!({"ok":true}),
            Err(_) => failed("Impossible d’enregistrer les dimensions de la fenêtre."),
        }
    }
}
