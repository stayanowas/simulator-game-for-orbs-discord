//! Validation des réglages et option explicite de démarrage avec Windows.
use serde_json::{Value, json};
use std::io;
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const STARTUP: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ENTRY: &str = "Orbs";

pub fn startup_enabled() -> bool {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    user.open_subkey(STARTUP)
        .and_then(|entries| entries.get_raw_value(ENTRY))
        .is_ok()
}

pub(super) fn set_startup(enabled: bool) -> io::Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let (entries, _) = user.create_subkey(STARTUP)?;
    if enabled {
        let executable = std::env::current_exe()?;
        return entries.set_value(ENTRY, &format!("\"{}\"", executable.display()));
    }
    match entries.delete_value(ENTRY) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub(super) fn defaults() -> Value {
    json!({
        "lang": "fr", "accent": "blurple", "default_method": "rpc",
        "start_with_windows": false, "show_fake_window": false,
        "auto_refresh": true, "reduced_motion": false, "onboarded": false,
        "playtime_hours": 0, "window": { "width": 1280, "height": 820 }
    })
}

/// La même validation sert au chargement et aux modifications partielles.
/// Une valeur illisible n’écrase jamais un réglage déjà valide.
pub(super) fn patch(mut base: Value, incoming: &Value) -> Value {
    let Some(fields) = incoming.as_object() else {
        return base;
    };
    for (field, value) in fields {
        let allowed = match field.as_str() {
            "lang" => matches!(value.as_str(), Some("en" | "fr")),
            "accent" => matches!(
                value.as_str(),
                Some("blurple" | "violet" | "emerald" | "rose" | "amber")
            ),
            "default_method" => matches!(value.as_str(), Some("process" | "rpc")),
            "window" => {
                for axis in ["width", "height"] {
                    if let Some(size) = value[axis]
                        .as_u64()
                        .filter(|n| (1..=i32::MAX as u64).contains(n))
                    {
                        base["window"][axis] = json!(size);
                    }
                }
                continue;
            }
            "playtime_hours" => {
                if let Some(hours) = value.as_i64() {
                    base[field] = json!(hours.clamp(0, 87_600));
                }
                continue;
            }
            _ => base[field].is_boolean() && value.is_boolean(),
        };
        if allowed {
            base[field] = value.clone();
        }
    }
    base
}
