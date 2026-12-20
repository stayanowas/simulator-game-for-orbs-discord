//! Découverte du client local et informations affichées par le diagnostic.
//! On ne garde ni chemins d’installation ni lignes brutes du journal.

use chrono::{Local, NaiveDateTime};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    env, fs,
    io::{self, Read, Seek, SeekFrom},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
};
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
};

pub(super) const PIPE_DIRECTORY: &str = r"\\.\pipe\";

/// Discord réserve dix noms simples. Ne jamais ouvrir un chemin obtenu de l’interface.
fn discord_pipe(name: &str) -> bool {
    matches!(
        name.as_bytes().strip_prefix(b"discord-ipc-"),
        Some([b'0'..=b'9'])
    )
}

pub(super) fn channels() -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(PIPE_DIRECTORY)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| file.file_name().into_string().ok())
        .filter(|file| discord_pipe(file))
        .collect();
    names.sort_unstable();
    names
}

fn discord_binary(wide: &[u16]) -> bool {
    let (name, _) = wide.split_at(wide.iter().position(|v| *v == 0).unwrap_or(wide.len()));
    let name = String::from_utf16_lossy(name);
    [
        "Discord.exe",
        "DiscordPTB.exe",
        "DiscordCanary.exe",
        "DiscordDevelopment.exe",
    ]
    .iter()
    .any(|exe| exe.eq_ignore_ascii_case(&name))
}

/// L’onglet Quêtes utilise ces identifiants pour ignorer les fenêtres d’autres applications.
pub(crate) fn discord_processes() -> Vec<u32> {
    // SAFETY: aucun pointeur fourni au système. Une erreur renvoie INVALID_HANDLE_VALUE.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    // SAFETY: on vient d’acquérir ce handle et OwnedHandle le fermera une seule fois.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut result = Vec::new();
    // SAFETY: la structure Windows ne contient que des champs numériques.
    // On renseigne sa taille avant l’appel et on garde le handle pendant la boucle.
    unsafe {
        let mut row: PROCESSENTRY32W = std::mem::zeroed();
        row.dwSize = std::mem::size_of_val(&row) as u32;
        let mut available = Process32FirstW(snapshot.as_raw_handle(), &mut row);
        while available != 0 {
            if discord_binary(&row.szExeFile) {
                result.push(row.th32ProcessID);
            }
            available = Process32NextW(snapshot.as_raw_handle(), &mut row);
        }
    }
    result
}

fn version_number(folder: &str) -> Option<(&str, Vec<u32>)> {
    let value = folder
        .strip_prefix("app-")
        .or_else(|| folder.strip_prefix("phoenix-"))?;
    let numbers = value
        .split('.')
        .map(str::parse::<u32>)
        .collect::<Result<_, _>>()
        .ok()?;
    Some((value, numbers))
}

fn installed_version() -> Option<String> {
    let root = PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Discord");
    fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let folder = entry.file_name();
            let (version, number) = version_number(folder.to_str()?)?;
            entry
                .file_type()
                .ok()?
                .is_dir()
                .then(|| (number, version.to_owned()))
        })
        .max()
        .map(|(_, version)| version)
}

pub(super) fn status() -> Value {
    let pipes = channels();
    json!({
        "running": !discord_processes().is_empty(),
        "ipc": !pipes.is_empty(),
        "version": installed_version(),
        "pipes": pipes,
    })
}

const LOG_BYTES: u64 = 2_000_000;
const DISPLAY_LIMIT: usize = 10;

fn read_tail(file: &mut (impl Read + Seek)) -> io::Result<Vec<u8>> {
    let size = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(size.saturating_sub(LOG_BYTES)))?;
    let mut tail = Vec::new();
    file.take(LOG_BYTES).read_to_end(&mut tail)?;
    Ok(tail)
}

fn timestamp(line: &str) -> Option<NaiveDateTime> {
    let date = line.strip_prefix('[')?.get(..19)?;
    NaiveDateTime::parse_from_str(date, "%Y-%m-%d %H:%M:%S").ok()
}

/// La clé du journal sert seulement à dédoublonner les annonces de Discord.
fn detection(line: &str) -> Option<(&str, &str)> {
    let (_, tail) = line.split_once("visibleGame=")?;
    let (name, details) = tail.split_once(" newPrimaryKey=")?;
    let name = name.trim();
    if name.is_empty() || name == "null" {
        return None;
    }
    Some((name, details.split_whitespace().next().unwrap_or_default()))
}

fn summarize(log: &str, since: NaiveDateTime) -> (Vec<Value>, usize) {
    let mut changes = 0;
    let mut unique = HashSet::new();
    let mut visible = VecDeque::with_capacity(DISPLAY_LIMIT);
    for line in log.lines() {
        let changed = line.contains("[RunningGameStore] Running Games Changed");
        if !changed && !line.contains("visibleGame=") {
            continue;
        }
        let Some(at) = timestamp(line).filter(|time| *time >= since) else {
            continue;
        };
        changes += usize::from(changed);
        if let Some((game, _)) = detection(line).filter(|item| unique.insert(*item)) {
            if visible.len() == DISPLAY_LIMIT {
                visible.pop_front();
            }
            visible.push_back(json!({"time": at.format("%H:%M:%S").to_string(), "game": game}));
        }
    }
    (visible.into(), changes)
}

pub fn recent_detections() -> (Vec<Value>, usize) {
    let Some(base) = env::var_os("APPDATA") else {
        return Default::default();
    };
    let path = PathBuf::from(base).join(r"discord\logs\renderer_js.log");
    let Ok(buffer) = fs::File::open(path).and_then(|mut file| read_tail(&mut file)) else {
        return Default::default();
    };
    let since = Local::now().naive_local() - chrono::Duration::minutes(30);
    summarize(&String::from_utf8_lossy(&buffer), since)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_discord_channels_and_processes() {
        assert!(discord_pipe("discord-ipc-0") && discord_pipe("discord-ipc-9"));
        for other in [
            "xdiscord-ipc-0",
            "discord-ipc-12",
            "discord-ipc-x",
            r"discord-ipc-1\other",
        ] {
            assert!(!discord_pipe(other));
        }
        assert!(discord_binary(
            &"DISCORDptb.exe\0other".encode_utf16().collect::<Vec<_>>()
        ));
        assert!(!discord_binary(
            &"OtherDiscord.exe".encode_utf16().collect::<Vec<_>>()
        ));
        assert!(version_number("app-1.10.0").unwrap().1 > version_number("app-1.9.9").unwrap().1);
        assert!(version_number("app-invalid").is_none());
    }

    #[test]
    fn diagnostics_only_export_game_and_time() {
        let log = "[2026-03-24 13:15:00.1] visibleGame=Old newPrimaryKey=a\n\
                   [2026-03-24 13:25:00.1] [RunningGameStore] Running Games Changed\n\
                   [2026-03-24 13:26:00.1] visibleGame=null newPrimaryKey=null\n\
                   [2026-03-24 13:27:00.1] visibleGame=Two Words newPrimaryKey=secret_path\n\
                   [2026-03-24 13:28:00.1] visibleGame=Two Words newPrimaryKey=secret_path";
        let since = timestamp("[2026-03-24 13:20:00]").unwrap();
        let (games, changes) = summarize(log, since);
        assert_eq!(changes, 1);
        assert_eq!(games, [json!({"game": "Two Words", "time": "13:27:00"})]);
    }

    #[test]
    fn limits_history_and_bytes_read() {
        let rows: String = (0..15)
            .map(|id| format!("[2026-03-24 12:45:00] visibleGame=Game {id} newPrimaryKey=x\n"))
            .collect();
        let (games, _) = summarize(&rows, timestamp("[2026-03-24 12:45:00]").unwrap());
        assert_eq!(games.len(), 10);
        assert_eq!(games[0]["game"], "Game 5");
        let mut file = io::Cursor::new(vec![b'x'; LOG_BYTES as usize + 8]);
        assert_eq!(read_tail(&mut file).unwrap().len(), LOG_BYTES as usize);
    }
}
