use crate::{
    catalog::Catalog,
    process::Processes,
    rpc::{self, Rpc},
    store::{self, Store},
};
use chrono::{Local, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::VecDeque, ffi::OsStr, os::windows::ffi::OsStrExt, path::PathBuf, ptr};
use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

#[derive(Deserialize)]
pub struct Request {
    pub id: u64,
    pub method: String,
    pub args: Vec<Value>,
}

impl Request {
    pub fn first(&self) -> &Value {
        self.args.first().unwrap_or(&Value::Null)
    }

    pub fn text(&self) -> &str {
        self.first().as_str().unwrap_or("")
    }
}

fn open(target: &OsStr) -> Value {
    let path: Vec<u16> = target.encode_wide().chain([0]).collect();
    // Only the application data directory and exact links from the About page are allowed.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    json!({"ok":result as isize > 32})
}

pub struct Bridge {
    dir: PathBuf,
    pub catalog: Catalog,
    pub store: Store,
    rpc: Rpc,
    processes: Processes,
    log: VecDeque<Value>,
}

impl Bridge {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            catalog: Catalog::new(dir.clone()),
            store: Store::new(dir.clone()),
            processes: Processes::new(dir.clone()),
            dir,
            rpc: Rpc::new(),
            log: VecDeque::new(),
        }
    }

    fn log(&mut self, message: &str) {
        if self.log.len() == 40 {
            self.log.pop_front();
        }
        self.log
            .push_back(json!({"at": Local::now().format("%H:%M:%S").to_string(),
            "msg":message.chars().take(500).collect::<String>()}));
    }

    fn activities(&mut self) -> Value {
        let sessions = self.processes.active();
        let running = self.rpc.running().or_else(|| sessions.last().cloned());
        json!({"running":running, "runningGames":sessions})
    }

    fn status(&mut self, bootstrap: bool) -> Value {
        let mut state = self.activities();
        state["ok"] = json!(true);
        state["discord"] = self.rpc.state();
        state["library"] = self.catalog.state();
        state["counts"] = json!({
            "games":state["library"]["count"], "favorites":self.store.favorites.len(),
            "recents":self.store.recents.len(), "presets":self.store.presets.len()
        });
        if bootstrap {
            state["version"] = json!(env!("CARGO_PKG_VERSION"));
            state["dataDir"] = json!(self.dir);
            state["settings"] = self.store.settings.clone();
            state["startup"] = json!(store::startup_enabled());
            state["favorites"] = json!(self.store.favorites);
            state["recents"] = json!(self.store.recents);
            state["presets"] = json!(self.store.presets);
        }
        state
    }

    fn get_game(&self, id: &str) -> Value {
        let Some(game) = self.catalog.game(id) else {
            return json!({"ok":false, "code":"not_found"});
        };
        let mut item = self.catalog.item(&game, &self.store.favorites);
        for key in ["executables", "aliases"] {
            item[key] = game.get(key).cloned().unwrap_or(json!([]));
        }
        item["ok"] = json!(true);
        item
    }

    fn remember(&mut self, info: &Value, game: Option<&Value>) {
        let id = info["gameId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| info["appId"].as_str());
        let mut snapshot = json!({
            "id":id, "name":info["name"], "icon":info["icon"], "banner":info["banner"],
            "steam":game.map(|g| &g["steam"]), "exe":game.map(|g| &g["exe"]),
            "method":info["kind"], "at":Utc::now().timestamp()
        });
        if info["kind"] == "process" {
            snapshot["exe"] = info["relativeExe"].clone();
            snapshot["durationMinutes"] = info["durationMinutes"].clone();
            snapshot["stopAt"] = info["stopAt"].clone();
            snapshot["visibleWindow"] = info["visibleWindow"].clone();
        }
        if !self.store.remember(&snapshot) {
            self.log("Enregistrement de l’historique impossible.");
        }
    }

    fn launch(&mut self, payload: &Value) -> Value {
        let game = payload["gameId"]
            .as_str()
            .and_then(|id| self.catalog.game(id))
            .map(|g| self.catalog.item(&g, &self.store.favorites));
        let process = payload["method"] == "process";
        let update = self
            .rpc
            .running()
            .is_some_and(|r| r["appId"] == payload["appId"]);
        let result = if process {
            let mut session = payload.clone();
            session["icon"] = json!(self.catalog.session_icon_url(payload, game.as_ref()));
            if let Some(item) = &game
                && session["banner"].as_str().is_none_or(str::is_empty)
            {
                session["banner"] = item["banner"].clone();
            }
            self.processes.launch(&session, &self.store.settings)
        } else {
            let id = payload["appId"].as_str().unwrap_or("").trim();
            if id.len() < 10 || !id.bytes().all(|n| n.is_ascii_digit()) {
                return json!({"ok":false, "code":"invalid_id"});
            }
            self.rpc
                .launch(payload, &self.store.settings, game.as_ref())
        };
        let info = match result {
            Ok(info) => info,
            Err(error) => {
                self.log(&error);
                return json!({"ok":false, "message":error,
                    "code":if process {"process_failed"} else {"rpc_error"}});
            }
        };
        if process {
            let _ = self.rpc.stop();
        }
        self.remember(&info, game.as_ref());
        let mut answer = self.activities();
        answer["ok"] = json!(true);
        answer["code"] = json!(if process {
            "process_started"
        } else if update {
            "updated"
        } else {
            "started"
        });
        answer
    }

    fn schedule(&mut self, request: &Request) -> Value {
        let Some(timer) = request.args.get(1).filter(|value| value.is_object()) else {
            return json!({"ok":false, "code":"invalid_timer"});
        };
        let result = self.processes.schedule(request.text(), timer);
        let mut answer = self.activities();
        answer["ok"] = json!(result.is_ok());
        if let Err(message) = result {
            answer["message"] = json!(message);
        }
        answer
    }

    fn stop(&mut self, request: &Request) -> Value {
        let mut count = 0;
        let mut ok = true;
        match request.method.as_str() {
            "stop_game" => ok = self.processes.stop(request.text()),
            "stop_all_processes" => count = self.processes.stop_all(),
            _ => {
                if let Err(message) = self.rpc.stop() {
                    self.log(&message);
                }
            }
        }
        let mut answer = self.activities();
        answer["ok"] = json!(ok);
        answer["code"] = json!(if ok { "stopped" } else { "not_running" });
        answer["count"] = json!(count);
        answer
    }

    fn diagnostics(&mut self) -> Value {
        let discord = self.rpc.state();
        let rpc = self.rpc.diagnostics();
        let library = self.catalog.state();
        let (detections, events) = rpc::recent_detections();
        let sessions = self.processes.active();
        let mut report = format!(
            "Orbs {} · Windows x64\nDiscord {}\nIPC {}\nRich Presence {}\nCatalogue {} ({})\nSessions {}\n",
            env!("CARGO_PKG_VERSION"),
            discord["version"].as_str().unwrap_or("—"),
            discord["pipes"],
            rpc["connecte"],
            library["count"],
            library["state"].as_str().unwrap_or("—"),
            sessions.len()
        );
        if let Some(error) = library["error"].as_str() {
            report.push_str(error);
            report.push('\n');
        }
        for item in &sessions {
            report.push_str(&format!(
                "• {} · PID {} · {} s\n",
                item["exe"].as_str().unwrap_or(""),
                item["pid"],
                item["elapsed"]
            ));
        }
        for event in &self.log {
            report.push_str(&format!(
                "{}  {}\n",
                event["at"].as_str().unwrap_or(""),
                event["msg"].as_str().unwrap_or("")
            ));
        }
        json!({"ok":true, "discord":discord, "rpc":rpc, "library":library, "text":report,
            "pipes":discord["pipes"], "events":events, "detections":detections, "log":self.log})
    }

    pub fn call(&mut self, request: &Request) -> Value {
        let id = request.text();
        match request.method.as_str() {
            "bootstrap" => self.status(true),
            "status" => self.status(false),
            "search_games" => {
                self.catalog
                    .search(&request.args, &self.store.favorites, &self.store.recents)
            }
            "get_game" => self.get_game(id),
            "refresh_library" => self.catalog.refresh(),
            "launch" => self.launch(request.first()),
            "schedule_game" => self.schedule(request),
            "stop_game" | "stop_all_processes" | "stop_presence" => self.stop(request),
            "toggle_favorite" => self.store.toggle_favorite(id),
            "save_preset" => self.store.save_preset(request.first()),
            "delete_preset" => self.store.delete_preset(id),
            "save_settings" => self.store.save_settings(request.first()),
            "clear_history" => self.store.clear_history(),
            "diagnostics" => self.diagnostics(),
            "open_data_folder" => open(self.dir.as_os_str()),
            "open_url"
                if matches!(
                    id,
                    "https://discord.com/developers/applications"
                        | "https://support.discord.com/hc/fr/articles/217511547"
                        | "https://polyformproject.org/licenses/noncommercial/1.0.0"
                ) =>
            {
                open(OsStr::new(id))
            }
            "debug_log" => {
                self.log(id);
                json!({"ok":true})
            }
            _ => json!({"ok":false, "code":"invalid_request"}),
        }
    }
}
