//! Orbs garde les préférences, favoris, activités récentes et configurations
//! dans des fichiers JSON séparés sous `%LOCALAPPDATA%\Orbs`. Le démarrage
//! automatique dépend aussi du registre Windows de l’utilisateur courant.

use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const MAX_RECENTS: usize = 24;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Orbs";

/// Copie en mémoire des données utilisées par l’interface. Les modifications
/// sont appliquées ici après la réussite de la sauvegarde correspondante.
pub struct Store {
    dir: PathBuf,
    pub settings: Value,
    pub favorites: Vec<String>,
    pub recents: Vec<Value>,
    pub presets: Vec<Value>,
}

/// Accepte aussi les fichiers qui commencent par une marque UTF-8 (BOM).
/// Si le fichier manque ou est illisible, l’appelant reçoit `null` et peut
/// choisir une liste vide ou les réglages par défaut.
fn read_json(path: &Path) -> Value {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
        .unwrap_or(Value::Null)
}

/// Écrit d’abord dans un fichier temporaire du même dossier. L’ancienne
/// version reste disponible si l’écriture du nouveau JSON échoue.
pub(crate) fn write_json(dir: &Path, name: &str, data: &Value) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".{name}.{}.tmp", Uuid::new_v4()));
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = (|| {
        let mut writer = BufWriter::new(file);
        serde_json::to_writer(&mut writer, data)?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        // On ferme le fichier avant de demander à Windows de le renommer.
        drop(writer);
        fs::rename(&temp, dir.join(name))
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn save_failed(message: &str) -> Value {
    json!({"ok": false, "code": "save_failed", "message": message})
}

/// Part des valeurs par défaut et vérifie chaque option séparément. Ainsi,
/// une hauteur de fenêtre invalide ne fait pas perdre la largeur ni la langue.
fn validated_settings(raw: &Value) -> Value {
    let mut settings = json!({
        "lang": "fr",
        "accent": "blurple",
        "start_with_windows": false,
        "auto_refresh": true,
        "reduced_motion": false,
        "show_fake_window": false,
        "default_method": "rpc",
        "playtime_hours": 0,
        "window": {"width": 1280, "height": 820},
        "onboarded": false
    });
    for (key, valid) in [
        ("lang", &["fr", "en"][..]),
        (
            "accent",
            &["blurple", "violet", "emerald", "rose", "amber"][..],
        ),
        ("default_method", &["rpc", "process"][..]),
    ] {
        if let Some(value) = raw[key].as_str().filter(|v| valid.contains(v)) {
            settings[key] = json!(value);
        }
    }
    for key in [
        "start_with_windows",
        "auto_refresh",
        "reduced_motion",
        "show_fake_window",
        "onboarded",
    ] {
        if raw[key].is_boolean() {
            settings[key] = raw[key].clone();
        }
    }
    if let Some(hours) = raw["playtime_hours"].as_i64() {
        settings["playtime_hours"] = json!(hours.clamp(0, 87_600));
    }
    for dimension in ["width", "height"] {
        if let Some(size) = raw["window"][dimension]
            .as_u64()
            .filter(|n| *n > 0 && *n <= i32::MAX as u64)
        {
            settings["window"][dimension] = json!(size);
        }
    }
    settings
}

// Les anciennes versions pouvaient enregistrer les identifiants Discord
// comme des nombres. Les convertir en texte évite de perdre des chiffres
// lorsque JavaScript lit de très grands identifiants.
fn identifier(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) if n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

/// Récupère les entrées de l’historique ou des presets dont l’identifiant
/// est lisible. Une entrée abîmée ne bloque pas la lecture des suivantes.
fn load_records(path: &Path) -> Vec<Value> {
    let Value::Array(items) = read_json(path) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|mut item| {
            let id = identifier(&item["id"])?;
            item["id"] = json!(id);
            if let Some(app_id) = identifier(&item["appId"]) {
                item["appId"] = json!(app_id);
            }
            Some(item)
        })
        .collect()
}

/// Vérifie si Windows possède une entrée de démarrage pour Orbs.
pub fn startup_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_raw_value(RUN_VALUE))
        .is_ok()
}

/// Ajoute le chemin de l’exécutable actuel au démarrage de la session Windows
/// ou retire uniquement l’entrée Orbs si l’utilisateur désactive cette option.
fn set_startup(enabled: bool) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if enabled {
        let executable = std::env::current_exe()?;
        key.set_value(RUN_VALUE, &format!("\"{}\"", executable.display()))
    } else {
        match key.delete_value(RUN_VALUE) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

impl Store {
    /// Au démarrage, conserve l’ordre des favoris en retirant les doublons
    /// et limite l’historique aux 24 entrées les plus récentes.
    pub fn new(dir: PathBuf) -> Self {
        let mut seen = HashSet::new();
        let favorites = read_json(&dir.join("favorites.json"))
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(identifier)
            .filter(|id| seen.insert(id.clone()))
            .collect();
        let mut recents = load_records(&dir.join("recents.json"));
        recents.truncate(MAX_RECENTS);
        Self {
            settings: validated_settings(&read_json(&dir.join("settings.json"))),
            favorites,
            recents,
            presets: load_records(&dir.join("presets.json")),
            dir,
        }
    }

    /// Le même bouton ajoute le jeu en tête des favoris ou le retire de la liste.
    pub fn toggle_favorite(&mut self, id: &str) -> Value {
        if id.is_empty() {
            return json!({"ok": false});
        }
        let mut favorites = self.favorites.clone();
        let active = if let Some(index) = favorites.iter().position(|v| v == id) {
            favorites.remove(index);
            false
        } else {
            favorites.insert(0, id.to_owned());
            true
        };
        if write_json(&self.dir, "favorites.json", &json!(favorites)).is_err() {
            return save_failed("Impossible d’enregistrer les favoris.");
        }
        self.favorites = favorites;
        json!({"ok": true, "fav": active, "count": self.favorites.len()})
    }

    /// Un nouveau lancement remplace l’entrée précédente du même identifiant
    /// et la fait remonter en tête de la page Récents.
    pub fn remember(&mut self, snapshot: &Value) -> bool {
        let mut recents = self.recents.clone();
        recents.retain(|old| old["id"] != snapshot["id"]);
        recents.insert(0, snapshot.clone());
        recents.truncate(MAX_RECENTS);
        if write_json(&self.dir, "recents.json", &json!(recents)).is_err() {
            return false;
        }
        self.recents = recents;
        true
    }

    /// Efface uniquement l’historique local des lancements.
    pub fn clear_history(&mut self) -> Value {
        if write_json(&self.dir, "recents.json", &json!([])).is_err() {
            return save_failed("Impossible d’effacer l’historique.");
        }
        self.recents.clear();
        json!({"ok": true})
    }

    /// Un preset est une configuration que l’on peut relancer. Une présence
    /// exige un identifiant Discord. Une simulation utilise les mêmes règles
    /// de validation du nom et du minuteur que lors d’un lancement manuel.
    pub fn save_preset(&mut self, payload: &Value) -> Value {
        let name = payload["name"].as_str().unwrap_or_default().trim();
        if name.is_empty() {
            return json!({"ok": false, "code": "name_required"});
        }
        let method = match payload["method"].as_str() {
            Some("process") => "process",
            Some("rpc" | "") => "rpc",
            None if payload["method"].is_null() => "rpc",
            _ => return json!({"ok": false, "code": "invalid_method"}),
        };
        let app_id = identifier(&payload["appId"]).unwrap_or_default();
        let app_id = app_id.trim();
        if method == "rpc" && (app_id.is_empty() || !app_id.bytes().all(|c| c.is_ascii_digit())) {
            return json!({"ok": false, "code": "invalid_id"});
        }

        let id = identifier(&payload["id"])
            .unwrap_or_else(|| Uuid::new_v4().simple().to_string()[..10].to_owned());
        let mut preset = json!({
            "id": id, "name": name, "method": method, "appId": app_id,
            "icon": payload["icon"],
            "createdAt": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
        });
        for field in ["details", "state", "largeImage", "largeText"] {
            preset[field] = json!(payload[field].as_str().unwrap_or_default());
        }
        if method == "process" {
            let options = match crate::process::options(payload) {
                Ok(options) => options,
                Err(message) => {
                    return json!({"ok": false, "code": "invalid_process", "message": message});
                }
            };
            preset["exe"] = options["exe"].clone();
            preset["durationMinutes"] = options["durationMinutes"].clone();
            preset["stopAt"] = options["stopAt"].clone();
            preset["visibleWindow"] = json!(
                payload["visibleWindow"]
                    .as_bool()
                    .unwrap_or(self.settings["show_fake_window"] == true)
            );
        }
        let mut presets = self.presets.clone();
        presets.retain(|p| p["id"] != preset["id"]);
        presets.insert(0, preset.clone());
        if write_json(&self.dir, "presets.json", &json!(presets)).is_err() {
            return save_failed("Impossible d’enregistrer le preset dans le dossier de données.");
        }
        self.presets = presets;
        json!({"ok": true, "preset": preset, "presets": self.presets})
    }

    /// Supprime le preset par son identifiant, même si plusieurs portent le même nom.
    pub fn delete_preset(&mut self, id: &str) -> Value {
        let mut presets = self.presets.clone();
        presets.retain(|p| p["id"] != id);
        if write_json(&self.dir, "presets.json", &json!(presets)).is_err() {
            return save_failed("Impossible d’enregistrer la suppression du preset.");
        }
        self.presets = presets;
        json!({"ok": true, "presets": self.presets})
    }

    /// L’interface peut envoyer un seul réglage. On le combine avec les autres
    /// avant de vérifier puis d’enregistrer l’ensemble.
    pub fn save_settings(&mut self, patch: &Value) -> Value {
        let mut merged = self.settings.clone();
        if let Some(fields) = patch.as_object() {
            for (key, value) in fields {
                if merged.get(key).is_some() {
                    merged[key] = value.clone();
                }
            }
        }
        let saved = validated_settings(&merged);
        if write_json(&self.dir, "settings.json", &saved).is_err() {
            return save_failed(
                "Impossible d’enregistrer les réglages. Vérifie l’accès au dossier de données.",
            );
        }
        // Seule une demande explicite touche au démarrage Windows. Si le
        // registre refuse le changement, on tente de restaurer le JSON précédent.
        if let Some(enabled) = patch["start_with_windows"].as_bool()
            && set_startup(enabled).is_err()
        {
            let _ = write_json(&self.dir, "settings.json", &self.settings);
            return save_failed("Impossible de modifier le démarrage avec Windows.");
        }
        self.settings = saved;
        json!({"ok": true, "settings": self.settings, "startup": startup_enabled()})
    }

    /// À la fermeture, conserve une taille suffisante pour afficher les commandes.
    pub fn save_window_size(&mut self, width: i64, height: i64) -> Value {
        let mut settings = self.settings.clone();
        settings["window"] = json!({
            "width": width.clamp(960, i32::MAX as i64),
            "height": height.clamp(640, i32::MAX as i64)
        });
        if write_json(&self.dir, "settings.json", &settings).is_err() {
            return save_failed("Impossible d’enregistrer les dimensions de la fenêtre.");
        }
        self.settings = settings;
        json!({"ok": true})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_validate_types_and_each_dimension_independently() {
        let settings = validated_settings(&json!({
            "window": {"width": 1440, "height": 200.5}, "lang": "en",
            "auto_refresh": 0, "playtime_hours": true, "onboarded": 1, "extra": 7
        }));
        assert_eq!(settings["window"], json!({"width": 1440, "height": 820}));
        assert_eq!(settings["lang"], "en");
        assert_eq!(settings["auto_refresh"], true);
        assert_eq!(settings["onboarded"], false);
        assert_eq!(settings["playtime_hours"], 0);
        assert!(settings.get("extra").is_none());
    }

    #[test]
    fn legacy_data_round_trips_and_failed_writes_preserve_state() {
        let dir = std::env::temp_dir().join(format!("orbs-test-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("favorites.json"), "\u{feff}[42, \"42\", null]").unwrap();
        fs::write(dir.join("settings.json"), "{broken").unwrap();
        let mut store = Store::new(dir.clone());
        assert_eq!(store.favorites, ["42"]);
        assert_eq!(store.settings["lang"], "fr");
        assert_eq!(store.toggle_favorite("43")["fav"], true);
        assert_eq!(store.save_window_size(900, 850)["ok"], true);
        let rpc = store.save_preset(&json!({"id": "test", "name": "Ancien", "appId": "12345"}));
        assert_eq!(rpc["preset"]["method"], "rpc");
        let process = store.save_preset(&json!({
            "method": "process", "name": "Jeu", "exe": "bin/game.exe", "durationMinutes": 20
        }));
        assert_eq!(process["preset"]["appId"], "");
        assert_eq!(process["preset"]["durationMinutes"], 20);
        let clock = store.save_preset(&json!({
            "method": "process", "name": "Horloge", "exe": "game.exe", "stopAt": "21:45"
        }));
        assert_eq!(clock["preset"]["stopAt"], "21:45");
        assert_eq!(clock["preset"]["durationMinutes"], 0);
        assert!(store.remember(&json!({"id": "old", "name": "Old"})));
        assert!(store.remember(&json!({"id": "old", "name": "New"})));
        let mut loaded = Store::new(dir.clone());
        assert_eq!(loaded.favorites, ["43", "42"]);
        assert_eq!(loaded.recents, [json!({"id": "old", "name": "New"})]);
        assert_eq!(
            loaded.settings["window"],
            json!({"width": 960, "height": 850})
        );
        assert_eq!(loaded.presets, store.presets);
        loaded.dir = dir.join("settings.json");
        assert_eq!(loaded.delete_preset("test")["code"], "save_failed");
        assert_eq!(loaded.presets, store.presets);
        assert_eq!(loaded.save_window_size(1200, 800)["ok"], false);
        assert_eq!(loaded.settings, store.settings);
        fs::remove_dir_all(dir).unwrap();
    }
}
