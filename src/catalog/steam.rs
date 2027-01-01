//! Public metadata only. Never fetch game binaries.
use serde_json::{Value, json};
use std::io::Read;

fn load(url: &str) -> Option<Value> {
    let response = super::source::fetch(url, "application/json", 9).ok()?;
    serde_json::from_reader(response.into_reader().take(6_000_000)).ok()
}

fn routes(entries: &Value) -> Vec<Value> {
    let mut paths = Vec::new();
    for row in entries
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .chain(entries.as_array().into_iter().flatten())
    {
        let platforms = row["config"]["oslist"].as_str().unwrap_or("");
        if !platforms.is_empty()
            && !platforms
                .split(',')
                .any(|s| s.trim().eq_ignore_ascii_case("windows"))
        {
            continue;
        }
        let Some(file) = row["executable"].as_str() else {
            continue;
        };
        let file = file.replace('\\', "/");
        if let Ok(valid) =
            crate::process::options(&json!({"exe":file.strip_prefix("./").unwrap_or(&file)}))
        {
            if !paths.contains(&valid["exe"]) {
                paths.push(valid["exe"].clone());
            }
        }
    }
    paths
}

pub fn steam(input: &Value) -> Value {
    if let Some(id) = input["id"]
        .as_u64()
        .filter(|v| *v > 0 && *v <= u32::MAX as u64)
    {
        if let Some(data) = load(&format!("https://api.steamcmd.net/v1/info/{id}")) {
            let items = routes(&data["data"][id.to_string()]["config"]["launch"]);
            return json!({"ok":true,"items":items});
        }
    } else if let Some(term) = input["query"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 500)
    {
        let encoded: String = term.bytes().map(|b| format!("%{b:02X}")).collect();
        if let Some(data) = load(&format!(
            "https://store.steampowered.com/api/storesearch/?term={encoded}&cc=FR&l=french"
        )) {
            let items: Vec<_> = data["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["type"] == "app" && v["id"].is_u64() && v["name"].is_string())
                .take(10)
                .map(|v| json!({"id":v["id"],"name":v["name"]}))
                .collect();
            return json!({"ok":true,"items":items});
        }
    }
    crate::protocol::failure("steam")
}

#[test]
fn windows_paths() {
    let entries = json!([{"executable":"Win64\\Orbs.exe"},{"executable":"../bad.exe"},{"executable":"run.exe","config":{"oslist":"linux"}}]);
    assert_eq!(routes(&entries), vec![json!("Win64/Orbs.exe")]);
}

#[test]
#[ignore = "Live SteamCMD lookup for the Windows launch path"]
fn squeakross_lookup() {
    let result = steam(&json!({"id":2871440}));
    assert_eq!(result["items"], json!(["Squeakross.exe"]));
}
