//! Contrat des messages entre le site intégré et Rust. À chaque requête
//! correspond une seule réponse portant le même numéro.
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[serde(rename = "window_action")]
    Window,
    Quit,
    Bootstrap,
    Status,
    Updates,
    Download,
    ApplyUpdate,
    Healthy,
    Ears,
    Steam,
    SearchGames,
    GetGame,
    RefreshLibrary,
    ResolveApp,
    Launch,
    StopGame,
    StopAllProcesses,
    StopPresence,
    ScheduleGame,
    DiscordQuestSnapshot,
    ToggleFavorite,
    ClearHistory,
    SaveSettings,
    SavePreset,
    DeletePreset,
    OpenDataFolder,
    OpenUrl,
    Diagnostics,
    DebugLog,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize, Debug)]
pub struct Request {
    pub id: u64,
    pub method: Action,
    #[serde(default)]
    pub args: Vec<Value>,
}
impl Request {
    pub fn parse(origin: &str, body: &str) -> Option<Self> {
        if origin != crate::desktop::HOME || body.len() > 1_048_576 {
            return None;
        }
        let req: Self = serde_json::from_str(body).ok()?;
        // Limite des entiers exacts JavaScript, utilisée aussi par reply().
        (req.id > 0 && req.id <= 9_007_199_254_740_991).then_some(req)
    }
    pub fn first(&self) -> &Value {
        self.args.first().unwrap_or(&Value::Null)
    }
    pub fn text(&self) -> &str {
        self.first().as_str().unwrap_or_default()
    }
}

pub fn failure(code: &str) -> Value {
    json!({"ok":false,"code":code})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::HOME;
    #[test]
    fn accepts_known_local_messages_only() {
        let body = r#"{"id":42,"method":"discord_quest_snapshot","args":[]}"#;
        let msg = Request::parse(HOME, body).unwrap();
        assert_eq!(msg.method, Action::DiscordQuestSnapshot);
        assert!(Request::parse("https://example.org/", body).is_none());
        for malformed in [
            "",
            "[]",
            "{}",
            r#"{"id":0,"method":"quit"}"#,
            r#"{"id":1,"method":"quit","args":false}"#,
        ] {
            assert!(Request::parse(HOME, malformed).is_none());
        }
        let huge = body.to_owned() + &" ".repeat(1_048_576);
        assert!(Request::parse(HOME, &huge).is_none());
    }
}
