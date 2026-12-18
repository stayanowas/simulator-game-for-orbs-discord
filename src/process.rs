use chrono::Utc;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::Arc,
    thread,
    time::Instant,
};
use uuid::Uuid;

const SESSION: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/simulation.exe"));
const BAD_NAME: &str =
    "Indique un nom .exe ou un chemin relatif valide, par exemple win64/jeu.exe.";
const BAD_DURATION: &str = "La durée doit être un nombre entier de minutes entre 0 et 1440.";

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

pub fn options(payload: &Value) -> Result<Value, String> {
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
    let duration = match payload.get("durationMinutes") {
        None => 0.0,
        Some(Value::String(s)) if s.is_empty() => 0.0,
        Some(Value::String(s)) => s.trim().parse::<u32>().map_err(|_| BAD_DURATION)? as f64,
        Some(n) => n.as_f64().ok_or(BAD_DURATION)?,
    };
    if !(0.0..=1440.0).contains(&duration) || duration.fract() != 0.0 {
        return Err(BAD_DURATION.into());
    }
    Ok(json!({"exe":exe,"durationMinutes":duration as u32}))
}

struct Session {
    child: Child,
    pipe: Option<Arc<ChildStdin>>,
    info: Value,
    started: Instant,
    directory: PathBuf,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Only the child we created can be stopped. No lookup by executable name or PID.
        drop(self.pipe.take());
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.directory);
    }
}

struct VisibleWindow<'a> {
    name: &'a str,
    language: &'a str,
    group: String,
}

fn spawn(
    directory: &Path,
    relative: &str,
    minutes: u64,
    window: Option<VisibleWindow<'_>>,
) -> io::Result<Child> {
    let path = directory.join(relative);
    fs::create_dir_all(path.parent().unwrap())?;
    // The path is a name for our embedded program, never an existing user executable.
    let mut image = File::create_new(&path)?;
    image.write_all(SESSION)?;
    drop(image);
    let mut command = Command::new(&path);
    command
        .current_dir(directory)
        .arg("--orbs-session")
        .arg(minutes.to_string());
    if let Some(window) = window {
        command.args([window.name, window.language, &window.group]);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

// Keep the window responsive while the icon loads. A pending download holds
// only a weak reference so closing a session immediately closes its input.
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
        if output.write_all(&(png.len() as u32).to_le_bytes()).is_ok() {
            let _ = output.write_all(&png);
        }
    });
}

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

    pub fn launch(&mut self, payload: &Value, settings: &Value) -> Result<Value, String> {
        let options = options(payload)?;
        let exe = options["exe"].as_str().unwrap();
        let minutes = options["durationMinutes"].as_u64().unwrap();
        let image = exe.rsplit('/').next().unwrap();
        let name = payload["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(image);
        let visible = payload["visibleWindow"]
            .as_bool()
            .unwrap_or(settings["show_fake_window"] == true);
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
        let mut child = spawn(&folder, exe, minutes, window).map_err(|e| {
            let _ = fs::remove_dir_all(&folder);
            format!("Démarrage impossible : {e}")
        })?;
        let pipe = Arc::new(child.stdin.take().expect("piped session stdin"));
        if visible && let Some(url) = payload["icon"].as_str() {
            send_icon(&pipe, url, &self.data_dir);
        }
        let info = json!({
            "instanceId":id, "kind":"process", "gameId":game_id, "name":name,
            "exe":image, "relativeExe":exe, "durationMinutes":minutes,
            "visibleWindow":visible, "pid":child.id(), "icon":payload["icon"],
            "banner":payload["banner"], "started":Utc::now().timestamp(), "elapsed":0
        });
        self.sessions.push(Session {
            child,
            pipe: Some(pipe),
            info: info.clone(),
            started: Instant::now(),
            directory: folder,
        });
        Ok(info)
    }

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

    pub fn stop(&mut self, id: &str) -> bool {
        let before = self.sessions.len();
        self.sessions.retain(|s| s.info["instanceId"] != id);
        self.sessions.len() != before
    }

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
    fn independent_sessions_cleanup() {
        let dir = std::env::temp_dir().join(format!("orbs-test-{}", Uuid::new_v4()));
        let mut manager = Processes::new(dir.clone());
        let payload = json!({"exe":"bin/OrbsSessionTest.exe","durationMinutes":1});
        let first = manager.launch(&payload, &Value::Null).unwrap();
        let second = manager.launch(&payload, &Value::Null).unwrap();
        assert_ne!(first["pid"], second["pid"]);
        // Verify that the GUI helper stays alive on the inherited pipe after startup.
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert_eq!(manager.active().len(), 2);
        assert!(manager.stop(first["instanceId"].as_str().unwrap()));
        assert_eq!(manager.active()[0]["instanceId"], second["instanceId"]);
        assert_eq!(manager.stop_all(), 1);
        assert_eq!(fs::read_dir(dir.join("sessions")).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }
}
