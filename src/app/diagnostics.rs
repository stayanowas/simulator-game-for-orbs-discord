//! Le journal d'Orbs est borné et reste uniquement en mémoire.
use super::App;
use chrono::Local;
use serde_json::{Value, json};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Journal(VecDeque<Value>);
impl Journal {
    pub(super) fn push(&mut self, message: &str) {
        if self.0.len() >= 40 {
            self.0.pop_front();
        }
        let time = Local::now().format("%H:%M:%S").to_string();
        let text: String = message.chars().take(500).collect();
        self.0.push_back(json!({"at":time,"msg":text}));
    }
}

impl App {
    pub(super) fn report(&self) -> Value {
        let discord = self.presence.state();
        let rpc = self.presence.diagnostics();
        let library = self.catalog.state();
        let sessions = self.sessions.active();
        let (detections, events) = crate::rpc::recent_detections();
        let mut lines = vec![
            format!("Orbs {} · Windows x64", env!("CARGO_PKG_VERSION")),
            format!("Discord {}", discord["version"].as_str().unwrap_or("—")),
            format!("IPC {}", discord["pipes"]),
            format!("Rich Presence {}", rpc["connecte"]),
            format!(
                "Catalogue {} ({})",
                library["count"],
                library["state"].as_str().unwrap_or("—")
            ),
            format!("Sessions {}", sessions.len()),
        ];
        if let Some(message) = library["error"].as_str() {
            lines.push(message.to_owned());
        }
        for s in &sessions {
            lines.push(format!(
                "• {} · PID {} · {} s",
                s["exe"].as_str().unwrap_or(""),
                s["pid"],
                s["elapsed"]
            ));
        }
        for item in &self.journal.0 {
            lines.push(format!(
                "{}  {}",
                item["at"].as_str().unwrap_or(""),
                item["msg"].as_str().unwrap_or("")
            ));
        }
        json!({"ok":true,"pipes":discord["pipes"],"discord":discord,"rpc":rpc,"library":library,
            "detections":detections,"events":events,"log":self.journal.0,"text":lines.join("\n")})
    }
}
#[cfg(test)]
mod tests {
    use super::Journal;
    #[test]
    fn caps_in_memory_log() {
        let mut log = Journal::default();
        for n in 0..50 {
            log.push(&n.to_string());
        }
        assert_eq!(log.0.len(), 40);
        assert_eq!(log.0[0]["msg"], "10");
        log.push(&"à".repeat(900));
        assert_eq!(log.0[39]["msg"].as_str().unwrap().chars().count(), 500);
    }
}
