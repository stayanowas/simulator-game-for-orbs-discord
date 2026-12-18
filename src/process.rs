//! Chaque simulation lance une copie du petit programme intégré à Orbs par build.rs.
//! Le nom du jeu sert à identifier la simulation sans lancer le jeu lui-même.
//! Chaque lancement a son propre dossier, son processus Windows et son minuteur.
use chrono::{DateTime, Local, NaiveTime, TimeZone, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

const SESSION: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/simulation.exe"));
const BAD_NAME: &str =
    "Indique un nom .exe ou un chemin relatif valide, par exemple win64/jeu.exe.";
const BAD_DURATION: &str = "La durée doit être un nombre entier de minutes entre 0 et 1440.";
const BAD_TIME: &str = "Indique une heure locale valide (HH:MM).";
const NOT_RUNNING: &str = "Cette simulation est déjà arrêtée.";

/// Une durée de zéro minute désactive le minuteur. Une heure précise désigne
/// la prochaine fois que l’horloge locale affichera cette heure.
#[derive(Clone, Copy)]
enum Schedule {
    Minutes(u32),
    At(NaiveTime),
}

impl Schedule {
    /// Vérifie les valeurs reçues de l’interface ou d’un préréglage.
    /// Une durée positive et une heure d’arrêt seraient deux consignes contradictoires.
    fn parse(payload: &Value) -> Result<Self, String> {
        let duration = match payload.get("durationMinutes") {
            None => 0.0,
            Some(Value::String(s)) if s.is_empty() => 0.0,
            Some(Value::String(s)) => s.trim().parse::<u32>().map_err(|_| BAD_DURATION)? as f64,
            Some(n) => n.as_f64().ok_or(BAD_DURATION)?,
        };
        if !(0.0..=1440.0).contains(&duration) || duration.fract() != 0.0 {
            return Err(BAD_DURATION.into());
        }
        let clock = match payload.get("stopAt") {
            None | Some(Value::Null) => "",
            Some(Value::String(clock)) => clock,
            _ => return Err(BAD_TIME.into()),
        };
        if clock.is_empty() {
            return Ok(Self::Minutes(duration as u32));
        }
        if duration != 0.0 {
            return Err("Choisis une durée ou une heure de fermeture.".into());
        }
        let at = NaiveTime::parse_from_str(clock, "%H:%M").map_err(|_| BAD_TIME)?;
        if at.format("%H:%M").to_string() != clock {
            return Err(BAD_TIME.into());
        }
        Ok(Self::At(at))
    }

    /// Efface l’ancien choix quand on passe d’une durée à une heure ou inversement.
    fn write_options(self, info: &mut Value) {
        match self {
            Self::Minutes(minutes) => {
                info["durationMinutes"] = json!(minutes);
                if info.get("stopAt").is_some() {
                    info["stopAt"] = Value::Null;
                }
            }
            Self::At(at) => {
                info["durationMinutes"] = json!(0);
                info["stopAt"] = json!(at.format("%H:%M").to_string());
            }
        }
    }

    /// Convertit la consigne en un instant UTC que le minuteur pourra comparer à l’heure actuelle.
    /// Un nouveau décompte part du moment où on le programme, même en cours de session.
    fn deadline(self, now: DateTime<Local>) -> Result<Option<DateTime<Utc>>, String> {
        match self {
            Self::Minutes(0) => Ok(None),
            Self::Minutes(minutes) => Ok(Some(
                now.to_utc() + chrono::Duration::minutes(minutes.into()),
            )),
            Self::At(time) => {
                let mut date = now.date_naive();
                // Lors du changement d’heure, la même minute peut se présenter deux fois
                // ou être sautée. On retient la première occurrence encore à venir.
                for _ in 0..3 {
                    let candidates = Local.from_local_datetime(&date.and_time(time));
                    for at in [candidates.earliest(), candidates.latest()]
                        .into_iter()
                        .flatten()
                    {
                        if at > now {
                            return Ok(Some(at.to_utc()));
                        }
                    }
                    date = date.succ_opt().ok_or(BAD_TIME)?;
                }
                Err(BAD_TIME.into())
            }
        }
    }
}

/// Ce fil d’exécution garde ouvert le canal qui relie Orbs à une seule simulation.
/// À l’échéance, il libère le canal et le programme de session détecte sa fermeture.
/// Le minuteur fonctionne ainsi même quand l’interface ne se rafraîchit plus.
fn watch_timer(_pipe: Arc<ChildStdin>, changes: Receiver<Option<DateTime<Utc>>>) {
    let mut deadline: Option<DateTime<Utc>> = None;
    loop {
        if let Some(at) = deadline {
            let Ok(remaining) = (at - Utc::now()).to_std() else {
                return;
            };
            // On relit l’horloge au moins une fois par seconde pour tenir compte
            // d’une sortie de veille. Une modification réveille aussitôt le minuteur.
            match changes.recv_timeout(remaining.min(Duration::from_secs(1))) {
                Ok(next) => deadline = next,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => continue,
            }
        } else {
            // Sans échéance, on attend une nouvelle consigne ou la fermeture de la session.
            let Ok(next) = changes.recv() else { return };
            deadline = next;
        }
    }
}

/// Vérifie un seul nom du chemin. Windows réserve certains noms comme CON ou
/// COM1, même avec une extension. Les segments « . » et « .. » sont aussi refusés.
fn valid_component(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part
            .chars()
            .any(|c| c.is_control() || r#"<>:"|?*"#.contains(c))
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    let suffix = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !suffix.is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
}

/// Seul un chemin relatif en .exe est accepté pour créer le fichier dans le dossier de la session.
fn parse_options(payload: &Value) -> Result<(String, Schedule), String> {
    let exe = payload["exe"]
        .as_str()
        .unwrap_or("")
        .trim()
        .replace('\\', "/");
    if exe.encode_utf16().count() > 240
        || !exe.split('/').all(valid_component)
        || !Path::new(&exe)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err(BAD_NAME.into());
    }
    Ok((exe, Schedule::parse(payload)?))
}

/// Prépare un préréglage sans démarrer de programme. La date d’arrêt sera calculée au lancement.
pub fn options(payload: &Value) -> Result<Value, String> {
    let (exe, schedule) = parse_options(payload)?;
    let mut options = json!({"exe":exe});
    schedule.write_options(&mut options);
    Ok(options)
}

/// Regroupe les ressources d’une simulation. L’interface ne reçoit qu’une copie de `info`.
struct Session {
    child: Child,
    timer: Option<SyncSender<Option<DateTime<Utc>>>>,
    info: Value,
    started: Instant,
    directory: PathBuf,
}

impl Session {
    fn schedule(&mut self, schedule: Schedule) -> Result<(), String> {
        let deadline = schedule.deadline(Local::now())?;
        // Le canal n’a pas de file d’attente. L’envoi ne réussit qu’une fois
        // la consigne reçue par le minuteur. On peut alors actualiser l’affichage.
        self.timer
            .as_ref()
            .ok_or(NOT_RUNNING)?
            .send(deadline)
            .map_err(|_| NOT_RUNNING)?;
        schedule.write_options(&mut self.info);
        self.info["deadline"] = json!(deadline.map(|at| at.timestamp()));
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Retirer cette session de la liste coupe son canal de commande.
        // On attend la fin de son propre processus avant de supprimer son dossier.
        // Les autres processus qui portent le même nom continuent de tourner.
        drop(self.timer.take());
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.directory);
    }
}

struct VisibleWindow<'a> {
    name: &'a str,
    language: &'a str,
    group: String,
}

fn spawn(directory: &Path, relative: &str, window: Option<VisibleWindow<'_>>) -> io::Result<Child> {
    let path = directory.join(relative);
    fs::create_dir_all(path.parent().unwrap())?;
    // create_new échoue si le fichier existe déjà. Seule la copie du programme
    // intégré à Orbs est écrite et lancée sous le nom choisi.
    let mut image = File::create_new(&path)?;
    image.write_all(SESSION)?;
    drop(image);
    let mut command = Command::new(&path);
    command.current_dir(directory).arg("--orbs-session");
    if let Some(window) = window {
        command.args([window.name, window.language, &window.group]);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

/// Charge l’icône en arrière-plan pour laisser la fenêtre réagir aux clics.
/// La référence faible permet de fermer la session pendant le téléchargement.
fn send_icon(pipe: &Arc<ChildStdin>, url: &str, data_dir: &Path) {
    let pipe = Arc::downgrade(pipe);
    let url = url.to_owned();
    let data_dir = data_dir.to_owned();
    thread::spawn(move || {
        let Some(png) = crate::catalog::session_icon(&url, &data_dir) else {
            return;
        };
        let Some(writer) = pipe.upgrade() else { return };
        let mut output = writer.as_ref();
        // Dans simulation.rs, receive_icon lit d’abord la taille sur quatre octets, puis le PNG.
        if output.write_all(&(png.len() as u32).to_le_bytes()).is_ok() {
            let _ = output.write_all(&png);
        }
    });
}

/// Suit uniquement les simulations lancées par cette instance d’Orbs.
pub struct Processes {
    data_dir: PathBuf,
    sessions: Vec<Session>,
}

impl Processes {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            data_dir: dir,
            sessions: Vec::new(),
        }
    }

    /// Crée une simulation avec ou sans fenêtre, puis fournit à l’interface
    /// l’identifiant dont elle aura besoin pour la programmer ou l’arrêter.
    pub fn launch(&mut self, payload: &Value, settings: &Value) -> Result<Value, String> {
        let (relative, schedule) = parse_options(payload)?;
        let exe = relative.as_str();
        let image = exe.rsplit('/').next().unwrap();
        let name = payload["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(image);
        let visible = payload["visibleWindow"]
            .as_bool()
            .unwrap_or(settings["show_fake_window"] == true);
        // Pour un jeu saisi à la main, le chemin fournit un identifiant stable
        // afin que Windows regroupe les fenêtres du même jeu dans la barre des tâches.
        let game_id = payload["gameId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| {
                format!(
                    "manual:{:.16}",
                    format!("{:x}", Sha256::digest(exe.to_lowercase().as_bytes()))
                )
            });
        // L’identifiant de session, lui, change à chaque lancement du même jeu.
        let id = Uuid::new_v4().simple().to_string();
        let root = self.data_dir.join("sessions");
        let folder = root.join(&id);
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        fs::create_dir(&folder).map_err(|e| e.to_string())?;
        let window = visible.then(|| VisibleWindow {
            name,
            language: settings["lang"].as_str().unwrap_or("fr"),
            group: format!("{:x}", Sha256::digest(game_id.as_bytes())),
        });
        let mut child = spawn(&folder, exe, window).map_err(|e| {
            let _ = fs::remove_dir_all(&folder);
            format!("Démarrage impossible : {e}")
        })?;
        let pipe = Arc::new(child.stdin.take().expect("piped session stdin"));
        if visible && let Some(url) = payload["icon"].as_str() {
            send_icon(&pipe, url, &self.data_dir);
        }
        let info = json!({
            "instanceId":id, "kind":"process", "gameId":game_id, "name":name,
            "exe":image, "relativeExe":exe, "stopAt":null,
            "visibleWindow":visible, "pid":child.id(), "icon":payload["icon"],
            "banner":payload["banner"], "started":Utc::now().timestamp(), "elapsed":0
        });
        let (sender, receiver) = mpsc::sync_channel(0);
        let mut session = Session {
            child,
            timer: Some(sender),
            info,
            started: Instant::now(),
            directory: folder,
        };
        thread::Builder::new()
            .name("orbs-timer".into())
            .spawn(move || watch_timer(pipe, receiver))
            .map_err(|e| e.to_string())?;
        session.schedule(schedule)?;
        let info = session.info.clone();
        self.sessions.push(session);
        Ok(info)
    }

    /// Modifie ou retire le minuteur de la session choisie si elle tourne encore.
    pub fn schedule(&mut self, id: &str, payload: &Value) -> Result<(), String> {
        let schedule = Schedule::parse(payload)?;
        let session = self
            .sessions
            .iter_mut()
            .find(|s| s.info["instanceId"] == id)
            .ok_or(NOT_RUNNING)?;
        if session
            .child
            .try_wait()
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Err(NOT_RUNNING.into());
        }
        session.schedule(schedule)
    }

    /// Retire les simulations terminées et calcule le temps écoulé pour les autres.
    pub fn active(&mut self) -> Vec<Value> {
        self.sessions
            .retain_mut(|s| !matches!(s.child.try_wait(), Ok(Some(_))));
        self.sessions
            .iter()
            .map(|s| {
                let mut item = s.info.clone();
                item["elapsed"] = json!(s.started.elapsed().as_secs());
                item
            })
            .collect()
    }

    /// Retirer une session de la liste déclenche automatiquement son nettoyage dans `drop`.
    pub fn stop(&mut self, id: &str) -> bool {
        let before = self.sessions.len();
        self.sessions.retain(|s| s.info["instanceId"] != id);
        self.sessions.len() != before
    }

    /// Le bouton « Tout arrêter » utilise le même nettoyage pour chaque session.
    pub fn stop_all(&mut self) -> usize {
        let count = self.sessions.len();
        self.sessions.clear();
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_names_and_minutes() {
        for name in [
            "",
            ".exe",
            "../game.exe",
            "game.cmd",
            "C:/game.exe",
            r"\\server\game.exe",
            "CON.exe",
            "win64/AuX.txt.exe",
            "com1.exe",
            "game.exe:stream",
            "foo./test.exe",
            "/game.exe",
            "a//b.exe",
        ] {
            assert!(options(&json!({"exe":name})).is_err(), "{name}");
        }
        for minutes in [
            json!(-1),
            json!(1.25),
            json!(1441),
            json!(false),
            json!("NaN"),
            Value::Null,
        ] {
            assert!(options(&json!({"exe":"test.exe", "durationMinutes":minutes})).is_err());
        }
        assert_eq!(
            options(&json!({"exe":r"jeu\test.EXE","durationMinutes":"1440"})).unwrap(),
            json!({"exe":"jeu/test.EXE", "durationMinutes":1440})
        );
    }

    #[test]
    fn clock_schedule_uses_the_next_local_minute_and_validates_payloads() {
        let start = Local
            .with_ymd_and_hms(2026, 2, 10, 23, 58, 42)
            .single()
            .unwrap();
        let clock = |time| {
            Schedule::parse(&json!({"stopAt":time}))
                .unwrap()
                .deadline(start)
                .unwrap()
                .unwrap()
                .with_timezone(&Local)
        };
        assert_eq!(
            clock("23:59").format("%F %T").to_string(),
            "2026-02-10 23:59:00"
        );
        assert_eq!(
            clock("00:00").format("%F %T").to_string(),
            "2026-02-11 00:00:00"
        );
        assert_eq!(
            clock("23:58").format("%F %T").to_string(),
            "2026-02-11 23:58:00"
        );
        assert_eq!(
            Schedule::Minutes(5)
                .deadline(start)
                .unwrap()
                .unwrap()
                .timestamp(),
            start.timestamp() + 300
        );
        assert!(Schedule::Minutes(0).deadline(start).unwrap().is_none());
        for invalid in [
            json!("7:30"),
            json!("24:00"),
            json!("12:60"),
            json!("12:34:56"),
            json!(42),
        ] {
            assert!(Schedule::parse(&json!({"stopAt":invalid})).is_err());
        }
        assert!(Schedule::parse(&json!({"stopAt":"12:30","durationMinutes":5})).is_err());
        let preset = options(&json!({"exe":"test.exe","stopAt":"07:30"})).unwrap();
        assert_eq!(
            preset,
            json!({"exe":"test.exe","stopAt":"07:30","durationMinutes":0})
        );
    }

    #[test]
    fn independent_sessions_cleanup() {
        let dir = std::env::temp_dir().join(format!("orbs-test-{}", Uuid::new_v4()));
        let mut manager = Processes::new(dir.clone());
        let payload = json!({"exe":"bin/OrbsSessionTest.exe","durationMinutes":1});
        let first = manager.launch(&payload, &Value::Null).unwrap();
        let second = manager.launch(&payload, &Value::Null).unwrap();
        assert_ne!(first["pid"], second["pid"]);
        // Les deux programmes doivent rester actifs tant que leurs canaux sont ouverts.
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert_eq!(manager.active().len(), 2);
        let id = first["instanceId"].as_str().unwrap();
        manager.schedule(id, &json!({"durationMinutes":5})).unwrap();
        let deadline = manager.active()[0]["deadline"].as_i64().unwrap();
        assert!((299..=300).contains(&(deadline - Utc::now().timestamp())));
        assert!(manager.schedule(id, &json!({"stopAt":"25:00"})).is_err());
        assert_eq!(manager.active()[0]["deadline"], deadline);
        manager.schedule(id, &json!({"stopAt":"09:45"})).unwrap();
        assert_eq!(manager.active()[0]["stopAt"], "09:45");
        manager.schedule(id, &json!({"durationMinutes":0})).unwrap();
        assert!(manager.active()[0]["deadline"].is_null());
        assert!(manager.active()[0]["stopAt"].is_null());
        assert_eq!(manager.active()[1]["deadline"], second["deadline"]);

        // On donne une échéance très proche au premier minuteur sans appeler active().
        // Le processus doit se terminer même sans interrogation de l’interface.
        let first = &mut manager.sessions[0];
        first
            .timer
            .as_ref()
            .unwrap()
            .send(Some(Utc::now() + chrono::Duration::milliseconds(100)))
            .unwrap();
        let limit = Instant::now() + Duration::from_secs(5);
        while first.child.try_wait().unwrap().is_none() {
            assert!(
                Instant::now() < limit,
                "automatic stop did not reach the helper"
            );
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(manager.active()[0]["instanceId"], second["instanceId"]);
        assert!(
            manager
                .schedule(id, &json!({"durationMinutes":10}))
                .is_err()
        );
        assert!(manager.stop(second["instanceId"].as_str().unwrap()));
        assert_eq!(manager.stop_all(), 0);
        assert_eq!(fs::read_dir(dir.join("sessions")).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
