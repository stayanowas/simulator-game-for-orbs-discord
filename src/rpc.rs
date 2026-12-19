//! Ce module gère la Rich Presence, l’activité qui apparaît sur le profil Discord.
//! Orbs communique avec Discord sur le même PC par un canal Windows appelé « tube nommé ».
//! Un seul fil d’exécution gère ce canal, y compris pendant les reconnexions.
use chrono::{Local, NaiveDateTime, Utc};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    env,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::PathBuf,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_NO_DATA, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Pipes::{PIPE_NOWAIT, SetNamedPipeHandleState},
    },
};

const ROOT: &str = r"\\.\pipe\";
const HEARTBEAT: Duration = Duration::from_secs(20);
const MAX_REPLY: usize = 1024 * 1024;

/// Recense les canaux locaux de Discord, de `discord-ipc-0` à `discord-ipc-9`.
fn pipes() -> Vec<String> {
    let Ok(entries) = fs::read_dir(ROOT) else {
        return Vec::new();
    };
    let mut names: Vec<_> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            name.strip_prefix("discord-ipc-")
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        })
        .collect();
    names.sort();
    names
}

/// Discord peut déjà être lancé alors que son canal de communication reste indisponible.
/// Le diagnostic vérifie donc aussi le nom des processus en cours.
pub(crate) fn discord_processes() -> Vec<u32> {
    // SAFETY: Windows reçoit la taille de la structure avant la première lecture.
    // Orbs libère la liste une seule fois, après la dernière lecture.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        let mut found = Vec::new();
        while more != 0 {
            let end = entry
                .szExeFile
                .iter()
                .position(|&n| n == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            if [
                "Discord.exe",
                "DiscordPTB.exe",
                "DiscordCanary.exe",
                "DiscordDevelopment.exe",
            ]
            .iter()
            .any(|candidate| name.eq_ignore_ascii_case(candidate))
            {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        found
    }
}

/// Déduit la version installée la plus récente des dossiers app-* de Discord.
/// La comparaison numérique place bien la version 1.10 après la version 1.9.
fn version() -> Option<String> {
    let base = PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Discord");
    fs::read_dir(base)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()?
                .strip_prefix("app-")
                .map(str::to_owned)
        })
        .max_by_key(|name| {
            name.split('.')
                .map(|s| s.parse::<u32>().unwrap_or(0))
                .collect::<Vec<_>>()
        })
}

/// Une réponse peut arriver en plusieurs morceaux. Chaque lecture reprend
/// au premier octet manquant sans repousser l’heure limite.
fn read_until(reader: &mut impl Read, mut bytes: &mut [u8], deadline: Instant) -> io::Result<()> {
    while !bytes.is_empty() {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                ErrorKind::TimedOut,
                "Discord n’a pas répondu à temps.",
            ));
        }
        match reader.read(bytes) {
            Ok(0) => {
                return Err(io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "Canal Discord fermé.",
                ));
            }
            Ok(n) => bytes = &mut bytes[n..],
            Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA as i32) => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Discord attend huit octets avant le contenu du message. Les quatre premiers
/// indiquent le type de message et les quatre suivants la taille du contenu.
fn write_frame(pipe: &mut impl Write, opcode: u32, body: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(body);
    pipe.write_all(&frame)
}

/// À la connexion, on attend le signal READY. Ensuite, l’identifiant unique
/// de chaque commande (`nonce`) permet de reconnaître sa réponse parmi les événements.
fn reply(pipe: &mut (impl Read + Write), nonce: Option<&str>, deadline: Instant) -> io::Result<()> {
    loop {
        let mut header = [0; 8];
        read_until(pipe, &mut header, deadline)?;
        let opcode = u32::from_le_bytes(header[..4].try_into().unwrap());
        let length = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
        if length > MAX_REPLY {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Réponse Discord trop volumineuse.",
            ));
        }
        let mut body = vec![0; length];
        read_until(pipe, &mut body, deadline)?;
        // Discord peut vérifier la connexion en pleine attente. On répond au
        // signal de type 3 par un signal de type 4, puis on reprend la lecture.
        match opcode {
            3 => {
                write_frame(pipe, 4, &body)?;
                continue;
            }
            4 => continue,
            1 | 2 => {}
            _ => {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "Trame Discord inconnue.",
                ));
            }
        }
        let response: Value = serde_json::from_slice(&body)?;
        if opcode == 2 || response["evt"] == "ERROR" {
            let message = response["data"]["message"]
                .as_str()
                .or_else(|| response["message"].as_str())
                .unwrap_or("Connexion Discord interrompue.");
            if message.eq_ignore_ascii_case("invalid client id") {
                return Err(io::Error::new(
                    ErrorKind::InvalidInput,
                    "ID d’application Discord invalide.",
                ));
            }
            let kind = if opcode == 2 {
                ErrorKind::BrokenPipe
            } else {
                ErrorKind::InvalidInput
            };
            return Err(io::Error::new(
                kind,
                message.chars().take(256).collect::<String>(),
            ));
        }
        let matches = match nonce {
            None => response["evt"] == "READY",
            Some(id) => response["cmd"] == "SET_ACTIVITY" && response["nonce"] == id,
        };
        if matches {
            return Ok(());
        }
    }
}

/// Ouvre un canal local et présente à Discord l’identifiant de l’application
/// dont on souhaite afficher l’activité.
fn handshake(name: &str, id: &str, deadline: Instant) -> io::Result<File> {
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(0) // SECURITY_ANONYMOUS: the pipe only needs application data.
        .open(format!("{ROOT}{name}"))?;
    // SAFETY: le canal et la valeur du mode restent valides pendant l’appel.
    // Windows accepte des pointeurs nuls pour les options réseau sur ce canal local.
    let ok = unsafe {
        SetNamedPipeHandleState(pipe.as_raw_handle(), &PIPE_NOWAIT, ptr::null(), ptr::null())
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let hello = json!({"v":1, "client_id":id});
    write_frame(&mut pipe, 0, &serde_json::to_vec(&hello)?)?;
    reply(&mut pipe, None, deadline)?;
    Ok(pipe)
}

/// Essaie les canaux disponibles dans un délai global de six secondes.
/// Un identifiant refusé interrompt la recherche dès le premier rejet.
fn connect(id: &str) -> io::Result<File> {
    let end = Instant::now() + Duration::from_secs(6);
    let mut error = io::Error::new(
        ErrorKind::NotFound,
        "Ouvre Discord pour Windows et réessaie.",
    );
    for name in pipes() {
        if Instant::now() >= end {
            break;
        }
        let deadline = end.min(Instant::now() + Duration::from_secs(3));
        match handshake(&name, id, deadline) {
            Ok(pipe) => return Ok(pipe),
            Err(e) if e.kind() == ErrorKind::InvalidInput => return Err(e),
            Err(e) => error = e,
        }
    }
    Err(error)
}

/// Associe l’activité au processus Orbs. La valeur JSON `null` demande à
/// Discord de retirer l’activité du profil.
fn publish(pipe: &mut File, activity: &Value) -> io::Result<()> {
    let nonce = uuid::Uuid::new_v4().to_string();
    let frame = json!({
        "cmd":"SET_ACTIVITY",
        "args":{"pid":std::process::id(), "activity":activity},
        "nonce":nonce
    });
    write_frame(pipe, 1, &serde_json::to_vec(&frame)?)?;
    let timeout = if activity.is_null() { 1 } else { 4 };
    reply(
        pipe,
        Some(&nonce),
        Instant::now() + Duration::from_secs(timeout),
    )
}

/// Réutilise la connexion tant qu’elle répond et la rétablit après une coupure.
fn refresh(pipe: &mut Option<File>, id: &str, activity: &Value) -> io::Result<()> {
    if let Some(current) = pipe {
        match publish(current, activity) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::InvalidInput => return Err(e),
            Err(_) => *pipe = None,
        }
    }
    let mut replacement = connect(id)?;
    publish(&mut replacement, activity)?;
    *pipe = Some(replacement);
    Ok(())
}

/// Chaque demande possède son propre canal de réponse pour signaler le résultat à l’interface.
struct Update {
    activity: Value,
    response: Sender<io::Result<()>>,
}

/// Regroupe les informations affichées et les moyens de piloter la présence en cours.
struct Active {
    running: Value,
    updates: Sender<Update>,
    connected: Arc<AtomicBool>,
    worker: thread::JoinHandle<io::Result<()>>,
}

impl Active {
    /// Vérifie que Discord accepte la première publication avant de lancer
    /// la mise à jour en arrière-plan.
    fn start(id: String, running: Value, mut activity: Value) -> io::Result<Self> {
        let mut pipe = None;
        refresh(&mut pipe, &id, &activity)?;
        let (updates, receiver) = mpsc::channel::<Update>();
        let connected = Arc::new(AtomicBool::new(true));
        let status = Arc::clone(&connected);
        let worker = thread::Builder::new()
            .name("orbs-rpc".into())
            .spawn(move || {
                loop {
                    match receiver.recv_timeout(HEARTBEAT) {
                        Ok(update) => {
                            let result = refresh(&mut pipe, &id, &update.activity);
                            status.store(pipe.is_some(), Ordering::Relaxed);
                            if result.is_ok() {
                                activity = update.activity;
                            }
                            let _ = update.response.send(result);
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            // Sans nouvelle demande pendant 20 secondes, on republie
                            // la dernière activité acceptée pour détecter les coupures.
                            let _ = refresh(&mut pipe, &id, &activity);
                            status.store(pipe.is_some(), Ordering::Relaxed);
                        }
                        Err(RecvTimeoutError::Disconnected) => {
                            // La fermeture du canal de commande signale l’arrêt.
                            // On retire la présence seulement si Discord est encore connecté.
                            return match pipe {
                                Some(mut pipe) => publish(&mut pipe, &Value::Null),
                                None => Ok(()),
                            };
                        }
                    }
                }
            })?;
        Ok(Self {
            running,
            updates,
            connected,
            worker,
        })
    }
}

fn text<'a>(payload: &'a Value, key: &str, default: &'a str) -> &'a str {
    payload[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default)
}

/// Prépare les champs transmis à Discord. On ignore les options vides
/// et on compte les caractères pour éviter de couper un caractère UTF-8.
fn build_activity(payload: &Value, started: i64) -> Value {
    let mut activity = json!({
        "details":text(payload, "details", "En jeu").chars().take(128).collect::<String>(),
        "timestamps":{"start":started},
        "type":0
    });
    let state = text(payload, "state", "");
    if !state.is_empty() {
        activity["state"] = json!(state.chars().take(128).collect::<String>());
    }
    let image = text(payload, "largeImage", "");
    if !image.is_empty() {
        activity["assets"] = json!({"large_image":image});
        let caption = text(payload, "largeText", "");
        if !caption.is_empty() {
            activity["assets"]["large_text"] = json!(caption.chars().take(128).collect::<String>());
        }
    }
    activity
}

/// Orbs gère une seule Rich Presence à la fois, indépendamment des fenêtres de simulation.
pub struct Rpc {
    active: Option<Active>,
}

impl Rpc {
    pub fn new() -> Self {
        Self { active: None }
    }

    /// Modifie la présence existante pour le même identifiant d’application.
    /// Un changement d’identifiant demande une nouvelle connexion.
    pub fn launch(
        &mut self,
        payload: &Value,
        settings: &Value,
        game: Option<&Value>,
    ) -> Result<Value, String> {
        let id = text(payload, "appId", "");
        if id.len() < 10 || !id.bytes().all(|c| c.is_ascii_digit()) {
            return Err("ID d’application Discord invalide (chiffres uniquement).".into());
        }
        let hours = settings["playtime_hours"]
            .as_i64()
            .unwrap_or(0)
            .clamp(0, 87600);
        // Discord calcule le temps affiché à partir de l’heure de début.
        // Le réglage en heures décale cette heure vers le passé.
        let started = Utc::now().timestamp() - hours * 3600;
        let activity = build_activity(payload, started);
        let artwork = |key: &str| {
            payload[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| game.and_then(|g| g[key].as_str()))
        };
        let running = json!({
            "kind":"rpc", "appId":id, "name":text(payload,"name","Jeu"),
            "gameId":payload["gameId"], "details":text(payload,"details",""),
            "state":text(payload,"state",""), "icon":artwork("icon"),
            "banner":artwork("banner"), "started":started, "elapsed":hours*3600
        });
        if let Some(active) = self.active.as_mut().filter(|a| a.running["appId"] == id) {
            let (response, reply) = mpsc::channel();
            active
                .updates
                .send(Update { activity, response })
                .map_err(|_| "Canal Discord fermé.")?;
            reply
                .recv()
                .map_err(|_| "Canal Discord fermé.")?
                .map_err(|e| e.to_string())?;
            active.running = running.clone();
        } else {
            let _ = self.stop();
            self.active = Some(
                Active::start(id.to_owned(), running.clone(), activity)
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(running)
    }

    /// Ferme le canal de commande et attend que le fil d’exécution ait terminé.
    pub fn stop(&mut self) -> Result<(), String> {
        if let Some(active) = self.active.take() {
            drop(active.updates);
            active
                .worker
                .join()
                .map_err(|_| "Communication Discord interrompue.")?
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Recalcule le temps écoulé localement pour actualiser le compteur de l’interface.
    pub fn running(&self) -> Option<Value> {
        let mut running = self.active.as_ref()?.running.clone();
        let now = Utc::now().timestamp();
        running["elapsed"] = json!((now - running["started"].as_i64().unwrap_or(now)).max(0));
        Some(running)
    }

    /// Décrit la disponibilité du client Discord, même sans présence active.
    pub fn state(&self) -> Value {
        let names = pipes();
        json!({"running":!discord_processes().is_empty(), "ipc":!names.is_empty(), "pipes":names, "version":version()})
    }

    /// Indique si Orbs dispose d’une connexion et quel identifiant elle utilise.
    pub fn diagnostics(&self) -> Value {
        let active = self.active.as_ref();
        json!({
            "connecte":active.is_some_and(|a| a.connected.load(Ordering::Relaxed)),
            "client_id":active.map(|a| &a.running["appId"]),
            "canaux_ipc":pipes()
        })
    }
}

impl Drop for Rpc {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Pour le diagnostic, lit au plus les deux derniers millions d’octets du journal
/// local de Discord et limite la recherche aux 30 dernières minutes.
pub fn recent_detections() -> (Vec<Value>, usize) {
    let Some(dir) = env::var_os("APPDATA") else {
        return Default::default();
    };
    let Ok(mut log) = File::open(PathBuf::from(dir).join(r"discord\logs\renderer_js.log")) else {
        return Default::default();
    };
    let limit = 2_000_000;
    let size = log.metadata().map_or(0, |info| info.len());
    let mut bytes = Vec::new();
    if log
        .seek(SeekFrom::Start(size.saturating_sub(limit)))
        .is_err()
        || log.take(limit).read_to_end(&mut bytes).is_err()
    {
        return Default::default();
    }
    parse_detections(
        &String::from_utf8_lossy(&bytes),
        Local::now().naive_local() - chrono::Duration::minutes(30),
    )
}

/// Compte les changements et renvoie jusqu’à dix détections distinctes.
/// La clé interne du jeu sert à éliminer les doublons. L’interface reçoit
/// uniquement le nom et l’heure de chaque détection.
fn parse_detections(log: &str, cutoff: NaiveDateTime) -> (Vec<Value>, usize) {
    let mut seen = HashSet::new();
    let mut games = Vec::new();
    let mut changes = 0;
    for line in log.lines() {
        let changed = line.contains("[RunningGameStore] Running Games Changed");
        if !changed && !line.contains("visibleGame=") {
            continue;
        }
        let Some(stamp) = line.strip_prefix('[').and_then(|s| s.get(..19)) else {
            continue;
        };
        let Ok(at) = NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S") else {
            continue;
        };
        if at < cutoff {
            continue;
        }
        changes += usize::from(changed);
        let Some((game, key)) = line
            .split_once("visibleGame=")
            .and_then(|(_, data)| data.split_once(" newPrimaryKey="))
        else {
            continue;
        };
        let game = game.trim();
        if game.is_empty() || game == "null" || !seen.insert((game, key.split_whitespace().next()))
        {
            continue;
        }
        games.push(json!({"game":game, "time":at.format("%H:%M:%S").to_string()}));
    }
    games.drain(..games.len().saturating_sub(10));
    (games, changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn ignores_unrelated_events_and_rejects_oversized_frames() {
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut frames = Vec::new();
        write_frame(&mut frames, 1, br#"{"evt":"READY"}"#).unwrap();
        write_frame(&mut frames, 1, br#"{"cmd":"SET_ACTIVITY","nonce":"42"}"#).unwrap();
        reply(&mut Cursor::new(frames), Some("42"), deadline).unwrap();
        let bad = vec![1, 0, 0, 0, 255, 255, 255, 255];
        assert_eq!(
            reply(&mut Cursor::new(bad), None, deadline)
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidData
        );
    }

    #[test]
    fn presence_omits_blank_values_and_limits_unicode_by_character() {
        let payload = json!({"details":"  ", "largeImage":"cover", "largeText":"é".repeat(160)});
        let activity = build_activity(&payload, 42);
        assert_eq!(activity["details"], "En jeu");
        assert!(activity.get("state").is_none());
        assert_eq!(activity["assets"]["large_text"], "é".repeat(128));
        assert_eq!(activity["timestamps"]["start"], 42);
    }

    #[test]
    fn logs_expose_only_distinct_recent_titles() {
        let log = "[2026-03-24 13:15:00.1] visibleGame=Old newPrimaryKey=a\n\
                   [2026-03-24 13:25:00.1] [RunningGameStore] Running Games Changed\n\
                   [2026-03-24 13:26:00.1] visibleGame=null newPrimaryKey=null\n\
                   [2026-03-24 13:27:00.1] visibleGame=Two Words newPrimaryKey=secret_path\n\
                   [2026-03-24 13:28:00.1] visibleGame=Two Words newPrimaryKey=secret_path";
        let cutoff =
            NaiveDateTime::parse_from_str("2026-03-24 13:20:00", "%Y-%m-%d %H:%M:%S").unwrap();
        let (games, count) = parse_detections(log, cutoff);
        assert_eq!(count, 1);
        assert_eq!(games, vec![json!({"game":"Two Words", "time":"13:27:00"})]);
    }
}
