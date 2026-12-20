//! Un préréglage conserve les options de lancement. La date de fermeture
//! d’une session reste calculée au moment de son démarrage.
use super::identifier;
use serde_json::{Value, json};
use uuid::Uuid;

fn invalid(code: &str) -> Value {
    json!({ "ok": false, "code": code })
}

pub(super) fn build(input: &Value, window_default: bool) -> Result<Value, Value> {
    let string = |field: &str| input[field].as_str().unwrap_or_default();
    let name = string("name").trim();
    if name.is_empty() {
        return Err(invalid("name_required"));
    }
    let method = match input["method"].as_str() {
        Some("process") => "process",
        Some("" | "rpc") => "rpc",
        None if input["method"].is_null() => "rpc",
        _ => return Err(invalid("invalid_method")),
    };
    let app = identifier(&input["appId"]).unwrap_or_default();
    if method == "rpc" && (app.is_empty() || !app.bytes().all(|b| b.is_ascii_digit())) {
        return Err(invalid("invalid_id"));
    }
    let id = identifier(&input["id"])
        .unwrap_or_else(|| Uuid::new_v4().simple().to_string()[..10].to_owned());
    let mut result = json!({
        "id": id, "name": name, "appId": app, "method": method,
        "icon": input["icon"], "createdAt": chrono::Utc::now().timestamp(),
        "details": string("details"), "state": string("state"),
        "largeImage": string("largeImage"), "largeText": string("largeText")
    });

    if method == "process" {
        // Réutiliser la validation du lancement évite d’enregistrer un
        // nom d’exécutable ou un minuteur qui serait ensuite refusé.
        let mut options = crate::process::options(input).map_err(
            |message| json!({"ok": false, "code": "invalid_process", "message": message}),
        )?;
        for key in ["exe", "durationMinutes", "stopAt"] {
            result[key] = options[key].take();
        }
        result["visibleWindow"] = json!(input["visibleWindow"].as_bool().unwrap_or(window_default));
    }
    Ok(result)
}
