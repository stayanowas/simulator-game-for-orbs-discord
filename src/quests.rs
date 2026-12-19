//! À la demande de l’utilisateur, Orbs lit les libellés visibles de la page Quêtes
//! déjà ouverte dans Discord. Le résultat dépend de ce que Windows peut lire à l’écran.
//! Cette lecture ne modifie ni la progression des quêtes ni le solde d’Orbs.
use crate::catalog::{Catalog, title_key};
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};

mod reader;

/// Seuls les noms des jeux quittent le lecteur. Les autres textes visibles
/// restent en mémoire le temps de l’analyse et ne sont pas enregistrés.
pub fn snapshot(catalog: &Catalog) -> Value {
    match reader::labels() {
        Ok(labels) => {
            let lines: Vec<_> = labels.iter().map(String::as_str).collect();
            json!({"ok":true, "games":game_names(quest_content(&lines), catalog)})
        }
        Err(code) => json!({"ok":false, "code":code}),
    }
}

// Discord peut réunir une carte dans un seul libellé ou séparer le verbe,
// le jeu et la durée. On ne joint jamais toute la page en une seule phrase.
static ACTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[•·|,:—–]\s*|\s-\s+)(?:joue[rzs]?|play(?:ing)?|stream(?:er|ez|ing|e)?|diffuse[rz]?)\b\s*").unwrap()
});
static DURATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|\s+)(?:(?:pendant|durant|for)\s+)?(?:(?:au moins|at least)\s+)?\d{1,3}\s*(?:min(?:ute)?s?|m|h(?:eures?)?|hours?)\b").unwrap()
});
static AFTER_TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:à|a|au|aux|sur|de|of|in|on)\s+").unwrap());
static BEFORE_GAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:(?i:à|au|aux)|a)\s+").unwrap());
static TRAILING_CONTEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)(?:^|\s+)(?:
        sur\s+(?:pc|console|mobile|discord|ordinateur|windows)
        |on\s+(?:pc|desktop|mobile|discord|console)
        |pour\s+(?:obtenir|gagner|recevoir|débloquer)
        |to\s+(?:earn|claim|get|unlock)
        |(?:à|pour)\s+(?:au\s+moins\s+)?un\s+ami
        |to\s+(?:at\s+least\s+)?(?:one|a)\s+friend
    )\b",
    )
    .unwrap()
});
static VIDEO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:watching|regard(?:e|ez|er)|visionn(?:e|ez|er)|vid[eé]os?|trailer|bande[- ]annonce)\b").unwrap()
});
static STATUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:terminée?s?|en cours|disponible|(?:accepter|commencer) la quête|réclamer|récupérer la récompense|in progress|available|(?:start|accept) quest|completed|claim reward)\b").unwrap()
});
static QUEST_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:quête(?: de jeu)?(?: pour)?|quest)\s*[:—-]?\s+|\s+(?:quest|quête)$")
        .unwrap()
});
static CARD_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:quête|quest)\s*[:：]").unwrap());
static ROBLOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\broblox\b").unwrap());
static QUEST_TAB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:toutes les quêtes|all quests)\b").unwrap());
static QUEST_BUTTON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:quête acceptée|(?:commencer|accepter) la quête|quest accepted|(?:start|accept) quest)$").unwrap()
});
static AUDIO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:écout(?:e|ez|er)|listen)\b").unwrap());
static NOT_A_GAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)^(?:
        à|a|au|aux|de|of|for|pendant|sur|on|in|[\d\s.,%]+
        |(?:(?:un|ce|le|the|this|a)\s+)?(?:jeu|game)(?:\s+.*)?
        |(?:(?:l['’])?un\s+(?:de\s+ces|des)|ces|les)\s+jeux(?:\s+.*)?
        |(?:(?:one|any)\s+of\s+)?(?:these|the)\s+(?:(?:selected|following|eligible)\s+)?games
        |pc|desktop|windows|mobile|discord|console|quêtes?|quests?
    )$|\b(?:orbs?|récompenses?|rewards?|minutes?|min|nitro|jouer|played)\b",
    )
    .unwrap()
});

/// Ignore la navigation avant la liste. Si l’onglet est hors écran, une
/// carte peut commencer par sa consigne, avec son titre au-dessus du cadre.
fn quest_content<'a>(lines: &'a [&'a str]) -> &'a [&'a str] {
    if let Some(start) = lines.iter().position(|line| QUEST_TAB.is_match(line)) {
        return &lines[start + 1..];
    }
    if lines
        .iter()
        .any(|line| CARD_HEADER.is_match(line) || QUEST_BUTTON.is_match(line))
    {
        return lines;
    }
    &[]
}

fn video_label(text: &str) -> bool {
    let text = text.trim().to_ascii_lowercase();
    VIDEO.is_match(&text) || (text.starts_with("watch ") && !text.starts_with("watch dogs"))
}

fn trim_label(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || "•·|—–-:,.«»“”\"".contains(c))
}

/// Isole le nom dans « Jouer 15 minutes à Roblox » et « Play Roblox for 15 minutes ».
/// Une consigne précise reste lisible même si le catalogue local n’est pas chargé.
fn objective(text: &str) -> Option<&str> {
    let time = DURATION.find(text)?;
    let title = if time.start() == 0 {
        let rest = trim_label(&text[time.end()..]);
        &rest[AFTER_TIME.find(rest)?.end()..]
    } else {
        let rest = text[..time.start()].trim();
        &rest[BEFORE_GAME.find(rest).map_or(0, |m| m.end())..]
    };
    let title = STATUS.split(title).next().unwrap_or_default();
    let end = TRAILING_CONTEXT
        .find(title)
        .map_or(title.len(), |m| m.start());
    let title = trim_label(&title[..end]);
    usable(title).then_some(title)
}

fn usable(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 140
        && !NOT_A_GAME.is_match(name)
        && !video_label(name)
        && !STATUS.is_match(name)
        && !name.contains("://")
}

/// Une instruction peut occuper plusieurs libellés accessibles voisins.
/// Une nouvelle action ou un bouton signale la fin de la carte courante.
fn read_objective(first: &str, rest: &[&str]) -> Option<String> {
    let mut task = first.trim().to_owned();
    for piece in rest.iter().take(4) {
        if let Some(title) = objective(&task) {
            return Some(title.to_owned());
        }
        // Après la durée, on ne complète que « 15 minutes à … ». Une phrase
        // déjà complète mais sans nom ne doit pas absorber la carte suivante.
        if let Some(duration) = DURATION.find(&task) {
            let suffix = trim_label(&task[duration.end()..]);
            if duration.start() != 0
                || (!suffix.is_empty() && suffix.split_whitespace().count() > 1)
            {
                break;
            }
        }
        if ACTION.is_match(piece)
            || video_label(piece)
            || AUDIO.is_match(piece)
            || STATUS.is_match(piece)
            // Une durée et la récompense peuvent partager le même libellé.
            || (piece.contains("Orbs") && !DURATION.is_match(piece))
            || QUEST_TITLE.is_match(piece)
            || piece.len() > 200
        {
            break;
        }
        if !task.is_empty() {
            task.push(' ');
        }
        task.push_str(piece);
    }
    objective(&task).map(str::to_owned)
}

/// « Quête : … » annonce une campagne. Privilégier le jeu nommé dans
/// sa consigne et exclure les campagnes audio ou vidéo, même si leur
/// titre figure aussi dans le catalogue des jeux.
fn skip_campaign_title(rest: &[&str]) -> bool {
    for (i, &text) in rest.iter().take(14).enumerate() {
        if CARD_HEADER.is_match(text) {
            break;
        }
        if video_label(text) || AUDIO.is_match(text) {
            return true;
        }
        if let Some(action) = ACTION.find(text) {
            return read_objective(&text[action.end()..], &rest[i + 1..]).is_some();
        }
    }
    false
}

/// Un titre isolé peut aussi désigner une campagne publicitaire. Dans ce cas
/// on exige une correspondance exacte avec un jeu ou un alias du catalogue local.
fn game_names(lines: &[&str], catalog: &Catalog) -> Vec<String> {
    let mut candidates = Vec::new();
    for (i, &line) in lines.iter().enumerate() {
        let line = line.trim();
        if video_label(line) || AUDIO.is_match(line) {
            continue;
        }
        let line = trim_label(line);
        let action = ACTION.find(line);
        if let Some(action) = action
            && let Some(name) = read_objective(&line[action.end()..], &lines[i + 1..])
        {
            candidates.push((name, true));
            continue;
        }
        if CARD_HEADER.is_match(line) && skip_campaign_title(&lines[i + 1..]) {
            continue;
        }

        let next = lines.get(i + 1).copied().unwrap_or_default();
        let play = action.is_some() || ACTION.is_match(next);
        let marked = STATUS.is_match(line)
            || QUEST_TITLE.is_match(line)
            || STATUS.is_match(next)
            || DURATION.is_match(next);
        let beside_video = video_label(next) || (i > 0 && video_label(lines[i - 1]));
        if !play && (!marked || beside_video) {
            continue;
        }
        let clean = STATUS.replace_all(line, "");
        let clean = QUEST_TITLE.replace_all(trim_label(&clean), "");
        let mut name = trim_label(&clean);
        if let Some(action) = ACTION.find(name) {
            name = trim_label(&name[action.end()..]);
            if let Some(prefix) = BEFORE_GAME.find(name) {
                name = trim_label(&name[prefix.end()..]);
            }
        }
        if usable(name) {
            candidates.push((name.to_owned(), false));
        }
    }

    // Conserve l’ordre de lecture. Un alias et le nom officiel d’un même jeu
    // donnent une seule ligne, même si plusieurs quêtes demandent d’y jouer.
    let keys = candidates.iter().map(|(name, _)| title_key(name)).collect();
    let known = catalog.exact_titles(&keys);
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter_map(|(name, explicit)| {
            let key = title_key(&name);
            let title = known.get(&key).or_else(|| explicit.then_some(&name))?;
            // Regrouper les expériences Roblox avant de retirer les doublons.
            // Seul le nom affiché dans les quêtes change, pas le catalogue.
            let display = if ROBLOX.is_match(&name) || ROBLOX.is_match(title) {
                "Roblox"
            } else {
                title.as_str()
            };
            seen.insert(title_key(display)).then(|| display.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests_cards;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::test_catalog;

    fn library() -> Catalog {
        test_catalog(vec![
            json!({"name":"Roblox"}),
            json!({"name":"ARK: Survival Ascended","aliases":["ARK Ascended", "ARK"]}),
            json!({"name":"ARK: Survival Evolved","aliases":["ARK"]}),
            json!({"name":"Été indien"}),
            json!({"name":"Rocket League®"}),
        ])
    }

    #[test]
    fn reads_games_on_either_side_of_the_duration_without_a_catalogue() {
        let lines = [
            "Quêtes",
            "1\u{202f}200 Orbs",
            "Jouer 15 minutes à Roblox",
            "Disponible",
            "Joue à ARK: Survival Ascended pendant 15 minutes sur PC.",
            "Accepter la quête",
            "Play ROBLOX for 15 minutes",
            "Play Hades II for 20 min to earn 200 Orbs",
            "Stream Rocket League to a friend for 15 minutes",
            "Jouez 10 min à Dune: Awakening pour gagner 100 Orbs",
            "Disponible, Play A Way Out on PC for 30 minutes",
            "Play Watch Dogs 2 for 15 minutes",
        ];
        assert_eq!(
            game_names(&lines, &test_catalog(vec![])),
            [
                "Roblox",
                "ARK: Survival Ascended",
                "Hades II",
                "Rocket League",
                "Dune: Awakening",
                "A Way Out",
                "Watch Dogs 2"
            ]
        );
    }

    #[test]
    fn combines_neighbouring_fragments_preserving_punctuation_and_unicode() {
        let lines = [
            "Jouer à",
            "ARK: Survival Ascended",
            "pendant",
            "15\u{00a0}minutes",
            "Play",
            "Counter-Strike 2",
            "for 15 min",
            "Jouer 15 minutes",
            "à",
            "Roblox",
            "• Jouez à Baldur’s Gate 3 sur PC pendant 30 minutes",
            "Play 10 minutes of No Man’s Sky",
            "Jouer à",
            "Overwatch 2",
            "20min",
        ];
        assert_eq!(
            game_names(&lines, &library()),
            [
                "ARK: Survival Ascended",
                "Counter-Strike 2",
                "Roblox",
                "Baldur’s Gate 3",
                "No Man’s Sky",
                "Overwatch 2"
            ]
        );
    }

    #[test]
    fn only_exact_titles_and_unambiguous_aliases_back_up_short_labels() {
        let lines = [
            "Roblox — Disponible",
            "rObLoX",
            "En cours",
            "Quête ARK Ascended",
            "Accept Quest",
            "ARK: Survival Ascended Quest",
            "ARK",
            "Disponible",
            "ETE INDIEN",
            "Jouer pendant 15 minutes",
            "Rocket League",
            "In progress",
            "Rocket",
            "Disponible",
            "Nom de campagne",
            "Terminée",
            "Nom de campagne",
            "Claim reward",
        ];
        assert_eq!(
            game_names(&lines, &library()),
            [
                "Roblox",
                "ARK: Survival Ascended",
                "Été indien",
                "Rocket League®"
            ]
        );
    }

    #[test]
    fn ignores_video_rewards_and_incomplete_instructions() {
        let lines = [
            "Quêtes",
            "Regarde la bande-annonce de Roblox",
            "Roblox",
            "Disponible",
            "Rocket League Quest",
            "Watch the Rocket League trailer for 2 minutes",
            "Play a game for 15 minutes",
            "Jouer à un jeu pendant 15 minutes",
            "Jouer pendant 15 minutes sur PC",
            "Play on PC for 15 minutes",
            "Jouer sur ordinateur pendant 30 minutes",
            "Quêtes terminées",
            "Jouer à",
            "Accepter la quête",
            "Play",
            "Watch a video for 5 minutes",
            "Play for 15 minutes",
            "500 Orbs",
            "Claim Reward",
            "Shop",
            "Messages privés",
        ];
        assert_eq!(game_names(&lines, &library()), Vec::<String>::new());
        assert!(game_names(&[], &library()).is_empty());
    }
}
