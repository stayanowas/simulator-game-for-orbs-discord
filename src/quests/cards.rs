//! Analyse des consignes françaises et anglaises par groupes de libellés.
//! Windows peut découper le verbe, le lien du jeu et la durée en plusieurs
//! éléments. Il faut les relier sans passer à la carte voisine.

use regex::Regex;
use std::sync::LazyLock;

pub(super) struct Candidate {
    pub title: String,
    pub from_instruction: bool,
}

// Les expressions sont compilées au premier usage, jamais dans la boucle
// qui parcourt les éléments accessibles.
macro_rules! pattern {
    ($name:ident, $expression:literal) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($expression).expect(stringify!($name)));
    };
}

pattern!(HEADER, r"(?i)^(?:quest|quête)\s*[:：]");
pattern!(
    TITLE,
    r"(?ix)
    ^(?:quest|quête(?:\s+de\s+jeu)?(?:\s+pour)?)\s*(?:[:：—-]\s*|\s+)
    | \s+(?:quest|quête)$
"
);
pattern!(
    PLAY,
    r"(?ix)
    (?:^|[•·|,:—–]\s*|\s+-\s+)
    (?:play(?:ing)?|joue[rzs]?|stream(?:e[rz]?|ing)?|diffuse[rz]?)\b\s*
"
);
pattern!(
    TIME,
    r"(?ix)
    (?:^|\s+)(?:(?:for|pendant|durant)\s+)?(?:(?:at\s+least|au\s+moins)\s+)?
    \d{1,3}\s*(?:m|min(?:ute)?s?|h(?:eures?)?|hours?)\b
"
);
// Le « A » majuscule peut ouvrir un titre anglais, par exemple A Way Out.
pattern!(PREFIX, r"^(?:a|(?i:à|au|aux))\s+");
pattern!(CONNECTOR, r"(?i)^(?:of|in|on|à|a|au|aux|sur|de)(?:\s+|$)");
pattern!(
    CONTEXT,
    r"(?ix)(?:^|\s+)(?:
    on\s+(?:pc|desktop|mobile|discord|console)
    |sur\s+(?:pc|console|mobile|discord|ordinateur|windows)
    |to\s+(?:earn|claim|get|unlock)
    |pour\s+(?:obtenir|gagner|recevoir|débloquer|déverrouiller)
    |to\s+(?:at\s+least\s+)?(?:one|a)\s+friend
    |(?:à|pour)\s+(?:au\s+moins\s+)?un\s+ami
)\b"
);
pattern!(
    STATUS,
    r"(?ix)\b(?:
    available|in\s+progress|completed|(?:start|accept)\s+quest|claim\s+reward|quest\s+accepted
    |terminée?s?|en\s+cours|disponible|(?:accepter|commencer)\s+la\s+quête
    |réclamer|récupérer\s+la\s+récompense|quête\s+acceptée
)\b"
);
pattern!(
    MEDIA,
    r"(?ix)
    ^(?:écout(?:e|ez|er)|listen)\b
    |\b(?:regard(?:e|ez|er)|visionn(?:e|ez|er)|vid[eé]os?|trailer|bande[- ]annonce|watching)\b
"
);
pattern!(REWARD, r"(?i)\b(?:orbs?|récompenses?|rewards?|nitro)\b");
pattern!(
    GENERIC,
    r"(?ix)^(?:
    (?:(?:a|the|this|un|ce|le)\s+)?(?:game|jeu)(?:\s+.*)?
    |(?:(?:l['’])?un\s+(?:de\s+ces|des)|ces|les)\s+jeux(?:\s+.*)?
    |(?:(?:any|one)\s+of\s+)?(?:the|these)\s+(?:(?:selected|following|eligible)\s+)?games
    |à|a|au|aux|sur|de|in|for|pendant|of|on|[\d\s.,%]+
    |pc|windows|desktop|mobile|console|discord|quests?|quêtes?
)$|\b(?:minutes?|min|jouer|played)\b"
);

pub(super) fn header(line: &str) -> bool {
    HEADER.is_match(line.trim())
}

fn media(line: &str) -> bool {
    // « Watch Dogs » est un nom de jeu, « Watch the trailer » une consigne vidéo.
    let watch = line
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case("watch "));
    MEDIA.is_match(line)
        || (watch
            && !line
                .get(..10)
                .is_some_and(|s| s.eq_ignore_ascii_case("watch dogs")))
}

fn strip(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || "•·|—–-:,.«»“”\"".contains(c))
}

fn acceptable(title: &str) -> bool {
    !title.is_empty()
        && title.chars().count() <= 140
        && !title.contains("://")
        && !GENERIC.is_match(title)
        && !STATUS.is_match(title)
        && !REWARD.is_match(title)
        && !media(title)
}

struct Label<'a> {
    text: &'a str,
    task: Option<&'a str>,
    media: bool,
    campaign: bool,
    status: bool,
    duration: bool,
}

impl<'a> Label<'a> {
    fn new(line: &'a str) -> Self {
        let text = line.trim();
        Self {
            text,
            task: PLAY.find(text).map(|verb| text[verb.end()..].trim()),
            media: media(text),
            campaign: header(text),
            status: STATUS.is_match(text),
            duration: TIME.is_match(text),
        }
    }

    fn can_continue(&self) -> bool {
        !self.campaign
            && !self.media
            && self.task.is_none()
            && self.text.len() <= 240
            && !TITLE.is_match(self.text)
            && (self.duration || (!self.status && !REWARD.is_match(self.text)))
    }
}

enum Progress<'a> {
    MissingText,
    NoTitle,
    Game(&'a str),
}

/// Accepte aussi bien « jouer à X pendant 15 minutes » que « jouer 15 minutes à X ».
fn inspect(task: &str) -> Progress<'_> {
    let Some(duration) = TIME.find(task) else {
        return Progress::MissingText;
    };
    let title = if duration.start() == 0 {
        let rest = strip(&task[duration.end()..]);
        if rest.is_empty() {
            return Progress::MissingText;
        }
        let Some(link) = CONNECTOR.find(rest) else {
            return Progress::NoTitle;
        };
        if rest.len() == link.end() {
            return Progress::MissingText;
        }
        // Garder la préposition dans « sur PC » afin d’écarter le nom de la plateforme.
        if CONTEXT.find(rest).is_some_and(|token| token.start() == 0) {
            return Progress::NoTitle;
        }
        &rest[link.end()..]
    } else {
        let before = task[..duration.start()].trim();
        &before[PREFIX.find(before).map_or(0, |p| p.end())..]
    };
    let cutoff = [STATUS.find(title), CONTEXT.find(title)]
        .into_iter()
        .flatten()
        .map(|m| m.start())
        .min()
        .unwrap_or(title.len());
    let game = strip(&title[..cutoff]);
    if acceptable(game) {
        Progress::Game(game)
    } else {
        Progress::NoTitle
    }
}

struct Instruction {
    title: String,
    consumed: usize,
}

fn instruction(labels: &[Label<'_>]) -> Option<Instruction> {
    let (first, rest) = labels.split_first()?;
    let mut task = first.task?.to_owned();
    for consumed in 1..=5 {
        match inspect(&task) {
            Progress::Game(title) => {
                return Some(Instruction {
                    title: title.to_owned(),
                    consumed,
                });
            }
            Progress::NoTitle => return None,
            Progress::MissingText if consumed == 5 => return None,
            Progress::MissingText => {
                let piece = rest
                    .get(consumed - 1)
                    .filter(|label| label.can_continue())?;
                if !task.is_empty() {
                    task.push(' ');
                }
                task.push_str(piece.text);
            }
        }
    }
    None
}

/// Une campagne peut avoir un nom différent du jeu ou inviter à regarder
/// une vidéo. Le premier objectif de la même carte permet de les distinguer.
fn prefer_task(rest: &[Label<'_>]) -> bool {
    for (index, label) in rest.iter().take(14).enumerate() {
        if label.campaign {
            break;
        }
        if label.media {
            return true;
        }
        if label.task.is_some() {
            return instruction(&rest[index..]).is_some();
        }
    }
    false
}

fn short_title(labels: &[Label<'_>], index: usize) -> Option<String> {
    let current = &labels[index];
    let next = labels.get(index + 1);
    let play = current.task.is_some() || next.is_some_and(|label| label.task.is_some());
    if !play {
        let marked = current.status
            || TITLE.is_match(current.text)
            || next.is_some_and(|label| label.status || label.duration);
        if !marked
            || next.is_some_and(|label| label.media)
            || (index > 0 && labels[index - 1].media)
        {
            return None;
        }
    }
    let raw = current.task.unwrap_or(current.text);
    let cleaned = STATUS.replace_all(raw, "");
    let cleaned = TITLE.replace_all(strip(&cleaned), "");
    let mut name = strip(&cleaned);
    if current.task.is_some()
        && let Some(prefix) = PREFIX.find(name)
    {
        name = strip(&name[prefix.end()..]);
    }
    if !acceptable(name) || (current.campaign && prefer_task(&labels[index + 1..])) {
        return None;
    }
    Some(name.to_owned())
}

pub(super) fn extract(lines: &[&str]) -> Vec<Candidate> {
    let labels: Vec<_> = lines.iter().map(|line| Label::new(line)).collect();
    let mut found = Vec::new();
    let mut i = 0;
    while let Some(label) = labels.get(i) {
        if !label.media {
            if let Some(task) = instruction(&labels[i..]) {
                // Ne pas retraiter comme titre isolé un lien déjà consommé.
                found.push(Candidate {
                    title: task.title,
                    from_instruction: true,
                });
                i += task.consumed;
                continue;
            }
            if let Some(title) = short_title(&labels, i) {
                found.push(Candidate {
                    title,
                    from_instruction: false,
                });
            }
        }
        i += 1;
    }
    found
}
