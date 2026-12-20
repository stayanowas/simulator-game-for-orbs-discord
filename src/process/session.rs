//! Une session possède le processus qu'elle crée et son dossier privé.
//! Elle ne recherche et n'arrête jamais d'autres programmes par leur nom.
use super::options::{Timer, relative_name};
use chrono::{DateTime, Local, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

const PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/session.exe"));

/// Le répertoire est créé exclusivement par cette instance. Si Windows
/// refuse le démarrage, sa destruction automatique enlève aussi le fichier.
struct Directory(PathBuf);
impl Directory {
    fn new(data: &Path, id: &str) -> io::Result<Self> {
        let root = data.join("sessions");
        fs::create_dir_all(&root)?;
        let folder = root.join(id);
        fs::create_dir(&folder)?;
        Ok(Self(folder))
    }
    fn prepare(&self, relative: &str) -> io::Result<Command> {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        // On écrit uniquement le binaire intégré, dans un nouveau fichier.
        File::create_new(&path)?.write_all(PROGRAM)?;
        let mut command = Command::new(path);
        command
            .arg("--orbs-session")
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(command)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn artwork(output: &Arc<ChildStdin>, url: &str, data: &Path) {
    // Le téléchargement ne garde pas la session en vie.
    let weak = Arc::downgrade(output);
    let source = url.to_owned();
    let base = data.to_owned();
    let _ = thread::Builder::new()
        .name("orbs-art".into())
        .spawn(move || {
            let Some(png) = crate::catalog::session_icon(&source, &base) else {
                return;
            };
            let Some(output) = weak.upgrade() else { return };
            let mut sink = output.as_ref();
            if (33..=1_048_576).contains(&png.len())
                && sink.write_all(&(png.len() as u32).to_le_bytes()).is_ok()
            {
                let _ = sink.write_all(&png);
            }
        });
}

pub(super) struct Session {
    pub id: String,
    _folder: Directory,
    child: Child,
    control: Option<Arc<ChildStdin>>,
    started: Instant,
    meta: Value,
    schedule: Timer,
    pub end: Option<DateTime<Utc>>,
}

impl Session {
    pub fn open(dir: &Path, source: &Value, settings: &Value) -> Result<Self, String> {
        let relative = relative_name(source)?;
        let timer = Timer::parse(source)?;
        let image = relative.rsplit('/').next().unwrap_or(&relative);
        let name = source["name"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(image);
        let visible = source["visibleWindow"]
            .as_bool()
            .unwrap_or(settings["show_fake_window"] == true);
        let game = source["gameId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let digest = format!("{:x}", Sha256::digest(relative.to_lowercase().as_bytes()));
                format!("manual:{}", &digest[..16])
            });
        let id = Uuid::new_v4().simple().to_string();
        let folder = Directory::new(dir, &id).map_err(|e| e.to_string())?;
        let mut command = folder.prepare(&relative).map_err(|e| e.to_string())?;
        if visible {
            let group = format!("{:x}", Sha256::digest(game.as_bytes()));
            command.args([name, settings["lang"].as_str().unwrap_or("fr"), &group]);
        }
        let now = Local::now();
        let end = timer.end(now)?;
        let mut child = command
            .spawn()
            .map_err(|e| format!("Démarrage impossible. {e}"))?;
        let input = Arc::new(child.stdin.take().expect("stdin configuré en canal"));
        if visible && let Some(url) = source["icon"].as_str().filter(|s| !s.is_empty()) {
            artwork(&input, url, dir);
        }
        let meta = json!({
            "kind":"process","instanceId":id,"started":now.timestamp(),"pid":child.id(),
            "name":name,"icon":source["icon"],"banner":source["banner"],"gameId":game,
            "exe":image,"relativeExe":relative,"visibleWindow":visible,
        });
        Ok(Self {
            id,
            child,
            control: Some(input),
            started: Instant::now(),
            _folder: folder,
            meta,
            schedule: timer,
            end,
        })
    }

    pub fn reschedule(&mut self, timer: Timer) -> Result<(), String> {
        self.end = timer.end(Local::now())?;
        self.schedule = timer;
        Ok(())
    }

    pub fn live(&mut self, now: DateTime<Utc>) -> bool {
        self.end.is_none_or(|t| t > now) && matches!(self.child.try_wait(), Ok(None))
    }

    pub fn info(&self) -> Value {
        let mut result = self.meta.clone();
        let (minutes, at) = self.schedule.fields();
        result["durationMinutes"] = json!(minutes);
        result["stopAt"] = json!(at);
        result["deadline"] = json!(self.end.map(|date| date.timestamp()));
        result["elapsed"] = json!(self.started.elapsed().as_secs());
        result
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        drop(self.control.take());
        // L'application ne doit pas se bloquer si la boîte de dialogue
        // ne répond plus. Le handle ne désigne que notre propre enfant.
        let limit = Instant::now() + Duration::from_secs(1);
        while let Ok(None) = self.child.try_wait() {
            if Instant::now() >= limit {
                if self.child.kill().is_ok() {
                    let _ = self.child.wait();
                }
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}
