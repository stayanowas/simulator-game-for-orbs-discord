//! Publication d’une présence via l’application Discord locale.
//! Le modèle d’affichage de la fenêtre et le document envoyé à Discord
//! sont distincts. Aucune donnée des quêtes ne transite par ce module.

mod desktop;
mod wire;

pub(crate) use desktop::discord_processes;
pub use desktop::recent_detections;

use chrono::Utc;
use serde_json::{Value, json};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use wire::Pipe;

const KEEP_ALIVE: Duration = Duration::from_secs(20);
const CLOSED: &str = "Canal Discord fermé.";

fn field<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn label(value: &str) -> String {
    value.chars().take(128).collect()
}

fn activity(input: &Value, start: i64) -> Value {
    let details = label(field(input, "details").unwrap_or("En jeu"));
    let mut body = json!({"type":0,"details":details,"timestamps":{"start":start}});
    if let Some(state) = field(input, "state") {
        body["state"] = json!(label(state));
    }
    if let Some(image) = field(input, "largeImage") {
        let mut assets = json!({"large_image":image});
        if let Some(caption) = field(input, "largeText") {
            assets["large_text"] = json!(label(caption));
        }
        body["assets"] = assets;
    }
    body
}

struct Presence {
    display: Value,
    activity: Value,
}

impl Presence {
    fn prepare(
        input: &Value,
        settings: &Value,
        game: Option<&Value>,
        now: i64,
    ) -> Result<Self, String> {
        let app = field(input, "appId")
            .filter(|id| id.len() >= 10 && id.bytes().all(|c| c.is_ascii_digit()))
            .ok_or("ID d’application Discord invalide (chiffres uniquement).")?;
        let image = |key| field(input, key).or_else(|| field(game?, key));
        let hours = settings["playtime_hours"]
            .as_i64()
            .unwrap_or_default()
            .clamp(0, 87_600);
        let elapsed = hours * 3600;
        let start = now - elapsed;
        let display = json!({
            "kind": "rpc", "appId": app, "gameId": input["gameId"],
            "name": field(input, "name").unwrap_or("Jeu"),
            "details": field(input, "details").unwrap_or_default(),
            "state": field(input, "state").unwrap_or_default(),
            "icon": image("icon"), "banner": image("banner"),
            "started": start, "elapsed": elapsed,
        });
        Ok(Self {
            display,
            activity: activity(input, start),
        })
    }
}

/// Le fil de publication est propriétaire du tube. Une panne de transport
/// justifie une reconnexion, une donnée refusée doit être corrigée par l’utilisateur.
fn publish(pipe: &mut Option<Pipe>, app: &str, body: &Value) -> io::Result<()> {
    if let Some(existing) = pipe {
        match existing.publish(body) {
            Err(error) if error.kind() != io::ErrorKind::InvalidInput => *pipe = None,
            result => return result,
        }
    }
    let mut fresh = Pipe::connect(app)?;
    fresh.publish(body)?;
    *pipe = Some(fresh);
    Ok(())
}

struct Change {
    activity: Value,
    answer: Sender<io::Result<()>>,
}

fn maintain(app: String, commands: Receiver<Change>, connected: Arc<AtomicBool>) -> io::Result<()> {
    let mut pipe = None;
    let mut last_accepted = None;
    loop {
        match commands.recv_timeout(KEEP_ALIVE) {
            Ok(change) => {
                let report = publish(&mut pipe, &app, &change.activity);
                if report.is_ok() {
                    last_accepted = Some(change.activity);
                }
                connected.store(pipe.is_some(), Ordering::Relaxed);
                let _ = change.answer.send(report);
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(body) = &last_accepted {
                    let _ = publish(&mut pipe, &app, body);
                    connected.store(pipe.is_some(), Ordering::Relaxed);
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                // Dans le protocole Discord, une activité nulle retire la présence.
                return pipe.map_or(Ok(()), |mut pipe| pipe.publish(&Value::Null));
            }
        }
    }
}

struct Session {
    display: Value,
    commands: Sender<Change>,
    connected: Arc<AtomicBool>,
    worker: JoinHandle<io::Result<()>>,
}

impl Session {
    fn create(app: String) -> io::Result<Self> {
        let (commands, inbox) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(false));
        let status = Arc::clone(&connected);
        let worker = thread::Builder::new()
            .name("orbs-presence".into())
            .spawn(move || maintain(app, inbox, status))?;
        Ok(Self {
            commands,
            connected,
            worker,
            display: Value::Null,
        })
    }

    fn set(&mut self, next: Presence) -> Result<Value, String> {
        let (answer, replies) = mpsc::channel();
        let change = Change {
            activity: next.activity,
            answer,
        };
        self.commands.send(change).map_err(|_| CLOSED)?;
        replies
            .recv()
            .map_err(|_| CLOSED)?
            .map_err(|e| e.to_string())?;
        // Garder les anciennes données affichées si Discord refuse cette modification.
        self.display = next.display;
        Ok(self.display.clone())
    }

    fn finish(self) -> Result<(), String> {
        drop(self.commands);
        self.worker
            .join()
            .map_err(|_| CLOSED)?
            .map_err(|e| e.to_string())
    }
}

/// Une session à la fois. Changer de jeu peut demander un autre client Discord.
#[derive(Default)]
pub struct Rpc {
    session: Option<Session>,
}

impl Rpc {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn launch(
        &mut self,
        payload: &Value,
        settings: &Value,
        game: Option<&Value>,
    ) -> Result<Value, String> {
        let next = Presence::prepare(payload, settings, game, Utc::now().timestamp())?;
        if let Some(session) = self.session.as_mut()
            && session.display["appId"] == next.display["appId"]
        {
            return session.set(next);
        }
        let _ = self.stop();
        let id = next.display["appId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let mut session = Session::create(id).map_err(|e| e.to_string())?;
        match session.set(next) {
            Ok(display) => {
                self.session = Some(session);
                Ok(display)
            }
            Err(reason) => {
                let _ = session.finish();
                Err(reason)
            }
        }
    }

    pub fn running(&self) -> Option<Value> {
        let session = self.session.as_ref()?;
        let mut view = session.display.clone();
        view["connected"] = json!(session.connected.load(Ordering::Relaxed));
        let now = Utc::now().timestamp();
        let start = view["started"].as_i64().unwrap_or(now);
        view["elapsed"] = json!((now - start).max(0));
        Some(view)
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.session.take().map_or(Ok(()), Session::finish)
    }

    pub fn state(&self) -> Value {
        desktop::status()
    }

    pub fn diagnostics(&self) -> Value {
        let session = self.session.as_ref();
        json!({
            "client_id": session.map(|v| &v.display["appId"]),
            "connecte": session.is_some_and(|s| s.connected.load(Ordering::Relaxed)),
            "canaux_ipc": desktop::channels(),
        })
    }
}

impl Drop for Rpc {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_limits_unicode_and_omits_blank_values() {
        let input = json!({"details":"  ", "largeImage":"cover", "largeText":"é".repeat(160)});
        let message = activity(&input, 42);
        assert_eq!(message["details"], "En jeu");
        assert!(message.get("state").is_none());
        assert_eq!(message["assets"]["large_text"], "é".repeat(128));
        assert_eq!(message["timestamps"]["start"], 42);
    }

    #[test]
    fn presence_uses_local_art_without_sending_it() {
        let payload = json!({"appId":"1234567890","gameId":"1","name":"Test","state":" Ok ","icon":"local-icon"});
        let game = json!({"banner":"local-banner"});
        let next =
            Presence::prepare(&payload, &json!({"playtime_hours":2}), Some(&game), 8000).unwrap();
        assert_eq!(next.display["banner"], "local-banner");
        assert_eq!(next.display["icon"], "local-icon");
        assert_eq!(next.display["elapsed"], 7200);
        assert_eq!(
            next.activity,
            json!({
                "details":"En jeu","type":0,"state":"Ok","timestamps":{"start":800},
            })
        );
    }

    #[test]
    fn invalid_ids_are_rejected_before_connection() {
        let mut rpc = Rpc::new();
        for bad in ["1234", "1234567890abc", ""] {
            assert!(
                rpc.launch(&json!({"appId":bad}), &Value::Null, None)
                    .is_err()
            );
        }
        assert!(rpc.running().is_none());
        assert!(rpc.stop().is_ok());
    }
}
