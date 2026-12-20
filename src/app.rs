//! Les préférences, la bibliothèque et l'état des activités se rejoignent ici.
//! La fenêtre envoie les modifications dans l'ordre et ne détient aucun handle
//! de processus, identifiant de connexion ou accès direct aux fichiers.
mod activity;
mod diagnostics;
use crate::{
    catalog::Catalog,
    desktop::windows,
    process::Sessions,
    protocol::{Action, Request, failure},
    rpc::Rpc,
    store::{self, Store},
};
use diagnostics::Journal;
use serde_json::{Value, json};
use std::{io, path::PathBuf};

pub struct App {
    pub catalog: Catalog,
    pub profile: Store,
    data: PathBuf,
    presence: Rpc,
    sessions: Sessions,
    journal: Journal,
}

impl App {
    pub fn open(data: PathBuf) -> io::Result<Self> {
        let profile = Store::new(data.clone());
        let auto_refresh = profile.settings["auto_refresh"] != false;
        Ok(Self {
            profile,
            catalog: Catalog::new(data.clone(), auto_refresh),
            sessions: Sessions::new(data.clone())?,
            data,
            presence: Rpc::new(),
            journal: Journal::default(),
        })
    }

    fn state(&self, initial: bool) -> Value {
        let mut response = self.activities();
        let library = self.catalog.state();
        let profile = &self.profile;
        response["counts"] = json!({
            "games":library["count"], "favorites":profile.favorites.len(),
            "recents":profile.recents.len(), "presets":profile.presets.len(),
        });
        response["library"] = library;
        response["discord"] = self.presence.state();
        if initial {
            response["version"] = json!(env!("CARGO_PKG_VERSION"));
            response["settings"] = profile.settings.clone();
            response["dataDir"] = json!(self.data);
            response["startup"] = json!(store::startup_enabled());
            response["favorites"] = json!(profile.favorites);
            response["presets"] = json!(profile.presets);
            response["recents"] = json!(profile.recents);
        }
        response
    }

    fn details(&self, id: &str) -> Value {
        let Some(record) = self.catalog.game(id) else {
            return failure("not_found");
        };
        let mut item = self.catalog.item(&record, &self.profile.favorites);
        for key in ["aliases", "executables"] {
            item[key] = record.get(key).cloned().unwrap_or_else(|| json!([]));
        }
        item["ok"] = Value::Bool(true);
        item
    }

    pub fn handle(&mut self, req: &Request) -> Value {
        use Action::*;
        let key = req.text();
        let input = req.first();
        match req.method {
            Bootstrap | Status => self.state(req.method == Bootstrap),
            SearchGames => {
                self.catalog
                    .search(&req.args, &self.profile.favorites, &self.profile.recents)
            }
            GetGame => self.details(key),
            RefreshLibrary => self.catalog.refresh(),
            Launch if input.is_object() => self.launch(input),
            StopGame | StopAllProcesses | StopPresence => self.stop(req.method, key),
            ScheduleGame => self.set_timer(key, req.args.get(1)),
            ToggleFavorite => self.profile.toggle_favorite(key),
            ClearHistory => self.profile.clear_history(),
            SavePreset if input.is_object() => self.profile.save_preset(input),
            DeletePreset => self.profile.delete_preset(key),
            SaveSettings if input.is_object() => self.profile.save_settings(input),
            OpenDataFolder => windows::open(self.data.as_os_str()),
            OpenUrl => windows::launch_url(key),
            Diagnostics => self.report(),
            DebugLog => {
                self.journal.push(key);
                json!({"ok":true})
            }
            _ => failure("invalid_request"),
        }
    }
}
