//! Page Quêtes en lecture seule. La vue ne reçoit que des noms de jeux.
//! Pas de bouton d’action, de suivi de progression ou d’écriture sur disque.

mod cards;
mod reader;

use crate::catalog::{Catalog, title_key};
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};

/// On ne traite que les pages comportant au moins un marqueur de quête.
/// En haut de page, le menu de navigation précède « Toutes les quêtes ».
/// Après défilement, le premier libellé peut déjà appartenir à une carte.
fn quest_content<'a>(lines: &'a [&'a str]) -> &'a [&'a str] {
    static TAB: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(?:all quests|toutes les quêtes)\b").unwrap());
    static ACTION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:quête acceptée|(?:commencer|accepter) la quête|quest accepted|(?:start|accept) quest)$").unwrap()
    });

    if let Some(start) = lines.iter().position(|label| TAB.is_match(label)) {
        &lines[start + 1..]
    } else if lines
        .iter()
        .any(|label| cards::header(label) || ACTION.is_match(label))
    {
        lines
    } else {
        &[]
    }
}

/// Les expériences hébergées sur Roblox partagent une seule ligne dans
/// cette liste. Le catalogue et les favoris conservent leurs noms d’origine.
fn display_name<'a>(raw: &str, resolved: &'a str) -> &'a str {
    static ROBLOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\broblox\b").unwrap());
    if ROBLOX.is_match(raw) || ROBLOX.is_match(resolved) {
        "Roblox"
    } else {
        resolved
    }
}

fn game_names(lines: &[&str], catalog: &Catalog) -> Vec<String> {
    let candidates = cards::extract(lines);
    let keys = candidates
        .iter()
        .map(|candidate| title_key(&candidate.title))
        .collect();
    let matches = catalog.exact_titles(&keys);
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for candidate in candidates {
        let key = title_key(&candidate.title);
        // Un nom placé dans une consigne de jeu reste valable hors ligne.
        // Un simple titre de campagne demande une confirmation du catalogue.
        let title = match matches.get(&key) {
            Some(found) => found,
            None if candidate.from_instruction => &candidate.title,
            None => continue,
        };
        let name = display_name(&candidate.title, title);
        if seen.insert(title_key(name)) {
            names.push(name.to_owned());
        }
    }
    names
}

pub fn snapshot(catalog: &Catalog) -> Value {
    match reader::read() {
        Err(issue) => json!({"ok": false, "code": issue.code()}),
        Ok(text) => {
            let labels: Vec<_> = text.iter().map(String::as_str).collect();
            let games = game_names(quest_content(&labels), catalog);
            json!({"ok": true, "games": games})
        }
    }
}

#[cfg(test)]
mod tests;
