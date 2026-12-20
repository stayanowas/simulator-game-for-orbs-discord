//! La présence et les sessions locales ont des cycles de vie distincts.
//! L'historique conserve les options réutilisables, jamais un PID ou une
//! ancienne date d'expiration.
use super::App;
use crate::protocol::{Action, failure};
use chrono::Utc;
use serde_json::{Value, json};

fn recent(info: &Value, game: Option<&Value>) -> Value {
    let id = info["gameId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| info["appId"].as_str());
    let mut entry = json!({
        "id":id,"name":info["name"],"method":info["kind"],"at":Utc::now().timestamp(),
        "icon":info["icon"],"banner":info["banner"],
        "exe":game.map(|g|&g["exe"]),"steam":game.map(|g|&g["steam"]),
    });
    if info["kind"] == "process" {
        entry["exe"] = info["relativeExe"].clone();
        for field in ["durationMinutes", "stopAt", "visibleWindow"] {
            entry[field] = info[field].clone();
        }
    }
    entry
}

impl App {
    pub(super) fn activities(&self) -> Value {
        let games = self.sessions.active();
        let highlight = self.presence.running().or_else(|| games.last().cloned());
        json!({"ok":true,"running":highlight,"runningGames":games})
    }

    fn session(&mut self, payload: &Value, game: Option<&Value>) -> Result<Value, String> {
        let mut request = payload.clone();
        request["icon"] = json!(self.catalog.session_icon_url(payload, game));
        if request["banner"].as_str().is_none_or(str::is_empty)
            && let Some(game) = game
        {
            request["banner"] = game["banner"].clone();
        }
        // Une session Windows ne publie pas de présence et ne doit pas non
        // plus effacer celle que la personne a explicitement lancée.
        self.sessions.start(request, self.profile.settings.clone())
    }

    pub(super) fn launch(&mut self, data: &Value) -> Value {
        let game = data["gameId"]
            .as_str()
            .and_then(|id| self.catalog.game(id))
            .map(|record| self.catalog.item(&record, &self.profile.favorites));
        let local = data["method"] == "process";
        let (operation, success, error) = if local {
            (
                self.session(data, game.as_ref()),
                "process_started",
                "process_failed",
            )
        } else {
            let app_id = data["appId"].as_str().unwrap_or("").trim();
            if app_id.len() < 10 || !app_id.bytes().all(|n| n.is_ascii_digit()) {
                return failure("invalid_id");
            }
            let update = self
                .presence
                .running()
                .is_some_and(|p| p["appId"] == app_id);
            let result = self
                .presence
                .launch(data, &self.profile.settings, game.as_ref());
            (
                result,
                if update { "updated" } else { "started" },
                "rpc_error",
            )
        };
        match operation {
            Ok(item) => {
                if !self.profile.remember(&recent(&item, game.as_ref())) {
                    self.journal.push("Impossible d’enregistrer l’historique.");
                }
                let mut answer = self.activities();
                if local {
                    // Plusieurs jeux de même nom peuvent coexister. Renvoyer
                    // l’identifiant exact permet de contrôler le bon démarrage.
                    answer["startedInstance"] = item["instanceId"].clone();
                }
                answer["code"] = json!(success);
                answer
            }
            Err(message) => {
                self.journal.push(&message);
                json!({"ok":false,"code":error,"message":message})
            }
        }
    }

    pub(super) fn set_timer(&self, id: &str, timer: Option<&Value>) -> Value {
        let Some(timer) = timer.filter(|v| v.is_object()) else {
            return failure("invalid_timer");
        };
        let result = self.sessions.schedule(id, timer);
        let mut response = self.activities();
        if let Err(message) = result {
            response["ok"] = Value::Bool(false);
            response["message"] = json!(message);
        }
        response
    }

    pub(super) fn stop(&mut self, action: Action, id: &str) -> Value {
        let stopped = match action {
            Action::StopGame => self.sessions.stop(Some(id)),
            Action::StopAllProcesses => self.sessions.stop(None),
            Action::StopPresence => self.presence.stop().map(|_| 0),
            _ => return failure("invalid_request"),
        };
        let mut reply = self.activities();
        let ok = match stopped {
            Ok(count) => {
                reply["count"] = json!(count);
                count != 0 || action != Action::StopGame
            }
            Err(error) => {
                self.journal.push(&error);
                reply["message"] = json!(error);
                false
            }
        };
        reply["ok"] = json!(ok);
        reply["code"] = json!(if ok { "stopped" } else { "not_running" });
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_replays_duration_without_old_deadline() {
        let event = json!({"kind":"process","gameId":"abc","relativeExe":"bin/game.exe","pid":77,
            "instanceId":"test","durationMinutes":15,"deadline":20,"visibleWindow":true});
        let item = recent(&event, None);
        assert_eq!(item["durationMinutes"], 15);
        assert_eq!(item["exe"], "bin/game.exe");
        for key in ["pid", "deadline", "instanceId"] {
            assert!(item.get(key).is_none());
        }
    }
    #[test]
    fn manual_presence_keeps_its_id() {
        let event = json!({"kind":"rpc","appId":"123456789012345678","gameId":""});
        assert_eq!(recent(&event, None)["id"], event["appId"]);
    }
}
