//! Un préréglage conserve une durée ou une heure locale. La date effective
//! n'est calculée qu'au moment du lancement ou du changement de minuteur.
use chrono::{DateTime, Local, NaiveTime, TimeZone, Utc};
use serde_json::{Value, json};
use std::path::Path;

const MINUTES: &str = "Indique une durée entière entre 0 et 1440 minutes.";
const CLOCK: &str = "L’heure doit respecter le format HH:MM.";
const BAD_PATH: &str =
    "Indique un nom .exe ou un chemin relatif valide, par exemple win64/jeu.exe.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Timer {
    #[default]
    Off,
    Delay(u16),
    Clock(NaiveTime),
}

impl Timer {
    pub fn parse(source: &Value) -> Result<Self, String> {
        let minutes = match source.get("durationMinutes") {
            None => 0,
            Some(Value::String(s)) if s.is_empty() => 0,
            Some(Value::String(s)) => s.trim().parse::<u16>().map_err(|_| MINUTES)?,
            Some(value) => {
                let amount = value.as_f64().ok_or(MINUTES)?;
                if amount.fract() != 0.0 || !(0.0..=1440.0).contains(&amount) {
                    return Err(MINUTES.into());
                }
                amount as u16
            }
        };
        if minutes > 1440 {
            return Err(MINUTES.into());
        }
        let at = match &source["stopAt"] {
            Value::Null => "",
            Value::String(s) => s.as_str(),
            _ => return Err(CLOCK.into()),
        };
        if at.is_empty() {
            return Ok(if minutes == 0 {
                Self::Off
            } else {
                Self::Delay(minutes)
            });
        }
        if minutes != 0 {
            return Err("Choisis une durée ou une heure de fermeture.".into());
        }
        let clock = NaiveTime::parse_from_str(at, "%H:%M").map_err(|_| CLOCK)?;
        if clock.format("%H:%M").to_string() != at {
            return Err(CLOCK.into());
        }
        Ok(Self::Clock(clock))
    }

    pub fn end(self, now: DateTime<Local>) -> Result<Option<DateTime<Utc>>, String> {
        match self {
            Self::Off => Ok(None),
            Self::Delay(value) => Ok(Some(
                now.to_utc() + chrono::Duration::minutes(i64::from(value)),
            )),
            Self::Clock(time) => {
                // Au changement d'heure, une minute peut apparaître deux fois
                // ou être absente. Chercher la première occurrence future.
                for day in now.date_naive().iter_days().take(3) {
                    let slots = Local.from_local_datetime(&day.and_time(time));
                    if let Some(next) = [slots.earliest(), slots.latest()]
                        .into_iter()
                        .flatten()
                        .find(|t| t > &now)
                    {
                        return Ok(Some(next.to_utc()));
                    }
                }
                Err(CLOCK.to_owned())
            }
        }
    }

    pub fn fields(self) -> (u16, Option<String>) {
        match self {
            Self::Off => (0, None),
            Self::Delay(n) => (n, None),
            Self::Clock(at) => (0, Some(at.format("%H:%M").to_string())),
        }
    }
}

fn allowed(segment: &str) -> bool {
    if segment.is_empty()
        || segment.ends_with(['.', ' '])
        || segment
            .chars()
            .any(|c| c.is_control() || r#"<>:"|?*"#.contains(c))
    {
        return false;
    }
    // Windows traite ces noms comme des périphériques même avec une extension.
    let base = segment
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    !["COM", "LPT"]
        .iter()
        .filter_map(|prefix| base.strip_prefix(prefix))
        .any(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
}

pub(super) fn relative_name(source: &Value) -> Result<String, String> {
    let file = source["exe"]
        .as_str()
        .ok_or(BAD_PATH)?
        .trim()
        .replace('\\', "/");
    let path = Path::new(&file);
    if !file.split('/').all(allowed)
        || file.encode_utf16().count() > 240
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err(BAD_PATH.into());
    }
    Ok(file)
}

pub fn options(source: &Value) -> Result<Value, String> {
    let file = relative_name(source)?;
    let (minutes, at) = Timer::parse(source)?.fields();
    let mut preset = json!({"exe":file,"durationMinutes":minutes});
    if let Some(time) = at {
        preset["stopAt"] = json!(time);
    }
    Ok(preset)
}
