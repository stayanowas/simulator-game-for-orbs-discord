//! À la demande de l’utilisateur, Orbs lit les libellés visibles de la page Quêtes
//! déjà ouverte dans Discord. Le résultat dépend de ce que Windows peut lire à l’écran.
//! Cette lecture ne modifie ni la progression des quêtes ni le solde d’Orbs.
use regex::Regex;
use serde_json::{Value, json};
use std::{
    env,
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

// Windows expose le texte des éléments de l’interface aux outils d’accessibilité.
// Ce script PowerShell intégré repère la rubrique Quêtes dans les fenêtres de Discord
// et renvoie ses libellés en JSON. L’interface d’Orbs ne lui fournit ni commande ni chemin.
const READ_QUEST_HOME: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$wpf = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\WPF'
Add-Type -Path (Join-Path $wpf 'UIAutomationTypes.dll')
Add-Type -Path (Join-Path $wpf 'UIAutomationClient.dll')
$root = [System.Windows.Automation.AutomationElement]::RootElement
$any = [System.Windows.Automation.Condition]::TrueCondition
$windows = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $any)
$found = $false
foreach ($window in $windows) {
    try {
        $process = Get-Process -Id $window.Current.ProcessId -ErrorAction Stop
        if ($process.ProcessName -notmatch '^Discord(PTB|Canary|Development)?$') { continue }
        $found = $true
        $nodes = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $any)
        $lines = [System.Collections.Generic.List[string]]::new()
        $limit = [Math]::Min($nodes.Count, 3000)
        for ($i = 0; $i -lt $limit -and $lines.Count -lt 180; $i++) {
            try {
                $node = $nodes.Item($i).Current
                if ($node.IsOffscreen) { continue }
                $name = (([string]$node.Name) -replace '\s+', ' ').Trim()
                if (!$name -or $name.Length -gt 1024) { continue }
                if (!$lines.Count -and $name -notmatch '^(Quests|Quêtes|Quest Home|Quêtes Discord)$') { continue }
                if ($name -match '^(Shop|Boutique|Nitro|Messages|Amis|Friends|Direct Messages|Messages privés)$') { break }
                if (!$lines.Count -or $name -ne $lines[$lines.Count - 1]) { $lines.Add($name) }
            } catch {}
        }
        if ($lines.Count -gt 1) {
            @{ok=$true; lines=$lines.ToArray()} | ConvertTo-Json -Compress -Depth 3
            exit
        }
    } catch {}
}
if ($found) { @{ok=$false; code='quest_home_not_visible'} | ConvertTo-Json -Compress }
else { @{ok=$false; code='discord_window_not_found'} | ConvertTo-Json -Compress }
"#;

/// Lance le lecteur Windows sans ouvrir de console. Au bout de douze secondes,
/// Orbs arrête le lecteur si celui-ci ne répond toujours pas.
fn labels() -> Result<Value, &'static str> {
    const FAILED: &str = "uia_unavailable";
    let exe = PathBuf::from(env::var_os("SystemRoot").ok_or(FAILED)?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut child = Command::new(exe)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-Command",
            READ_QUEST_HOME,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| FAILED)?;
    let stdout = child.stdout.take().ok_or(FAILED)?;
    // On lit la sortie pendant que PowerShell écrit. Sur une page très remplie,
    // attendre la fin du script avant de lire pourrait bloquer les deux programmes.
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(1024 * 1024)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(FAILED),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(40)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if other.is_err() {
                    FAILED
                } else {
                    "uia_timeout"
                });
            }
        }
    }
    let bytes = reader.join().map_err(|_| FAILED)?.map_err(|_| FAILED)?;
    serde_json::from_slice(&bytes).map_err(|_| FAILED)
}

/// Renvoie les informations reconnues ou un code qui permet à l’interface
/// de distinguer une page masquée, un client absent et un échec de lecture.
pub fn snapshot() -> Value {
    match labels() {
        Ok(raw) if raw["ok"] == true => {
            let lines: Vec<_> = raw["lines"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            parse(&lines)
        }
        Ok(raw) => json!({"ok":false, "code":raw["code"]}),
        Err(code) => json!({"ok":false, "code":code}),
    }
}

/// Repère le solde avant ou après le mot « Orbs », puis cherche les états
/// en français ou en anglais. Chaque titre ne compte qu’une fois.
fn parse(lines: &[&str]) -> Value {
    let balance_re =
        Regex::new(r"(?i)\b(\d[\d\p{Zs},.]*)\s+Orbs?\b|\bOrbs?\s*[:：]?\s*(\d[\d\p{Zs},.]*)")
            .unwrap();
    let joined = lines.join("\n");
    let balance = balance_re
        .captures(&joined)
        .and_then(|captures| captures.get(1).or_else(|| captures.get(2)))
        .map(|m| m.as_str().split_whitespace().collect::<String>());
    let status_re = Regex::new(
        r"(?i)\b(?:(?P<done>completed|complete|terminée?s?|réussi[es]?)|in progress|available|start quest|en cours|disponible|commencer|réclamer|claim reward)\b"
    ).unwrap();
    let mut quests: Vec<Value> = Vec::new();
    let mut completed = 0;
    for (i, &line) in lines.iter().enumerate() {
        let Some(status) = status_re.captures(line) else {
            continue;
        };
        let rest = status_re.replace_all(line, "");
        let mut title = rest.trim_matches([' ', '-', ':', '·', '—']);
        // Si un libellé contient seulement l’état, le titre peut se trouver juste avant.
        if title.is_empty() && i > 1 && lines[i - 1].chars().count() < 140 {
            let previous = lines[i - 1];
            if !status_re.is_match(previous) && !balance_re.is_match(previous) {
                title = previous;
            }
        }
        if title.is_empty() || quests.iter().any(|q| q["title"] == title) {
            continue;
        }
        let done = status.name("done").is_some();
        completed += usize::from(done);
        let state = if done { "completed" } else { "pending" };
        quests.push(json!({"title":title, "status":state, "detail":line}));
    }
    json!({"ok":true, "balance":balance, "quests":quests, "completed":completed, "pending":quests.len()-completed})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_languages_and_deduplicates_visible_cards() {
        let result = parse(&[
            "Quêtes",
            "1\u{202f}200 Orbs",
            "Moon — Terminée",
            "Moon — Terminée",
            "Sun",
            "In progress",
            "Other page text",
        ]);
        assert_eq!(result["balance"], "1200");
        assert_eq!(result["completed"], 1);
        assert_eq!(result["pending"], 1);
        assert_eq!(result["quests"][1]["title"], "Sun");
        assert!(!result.to_string().contains("Other page text"));
        assert_eq!(parse(&["Quest Home", "Orbs: 20"])["balance"], "20");
    }
}
