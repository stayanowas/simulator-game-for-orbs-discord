//! Index immuable d’une version du catalogue. On prépare les clés une fois
//! au chargement, en conservant les libellés originaux pour l’affichage.
use super::{artwork, strings, text};
use crate::store::identifier;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

fn folded(label: &str) -> String {
    label
        .trim()
        .nfkd()
        .filter(|&ch| canonical_combining_class(ch) == 0)
        .flat_map(char::to_lowercase)
        .collect()
}

/// Les quêtes peuvent omettre les signes de marque déposée ou présenter
/// une apostrophe typographique. Conserver les sous-titres et les numéros.
pub(crate) fn title_key(label: &str) -> String {
    folded(&label.replace(['™', '®'], "").replace('’', "'"))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

struct Entry {
    game: Value,
    title: String,
    search: String,
}

impl Entry {
    fn new(game: Value) -> Self {
        let title = folded(text(&game["name"]));
        let mut search = title.clone();
        let other_names = strings(&game["aliases"]).chain(strings(&game["executables"]));
        for label in other_names {
            search.push(' ');
            search.push_str(&folded(label));
        }
        Self {
            game,
            title,
            search,
        }
    }

    /// Une recherche par nom passe avant un alias ou un nom d’exécutable.
    fn rank(&self, needle: &str) -> (u8, &str) {
        let score = match self.title.find(needle) {
            Some(0) if self.title == needle => 0,
            Some(0) => 1,
            Some(_) => 2,
            None => 3,
        };
        (score, &self.title)
    }
}

#[derive(Default)]
pub(super) struct Index {
    rows: Vec<Entry>,
    ids: HashMap<String, usize>,
    titles: HashMap<String, Option<usize>>,
}

impl Index {
    pub fn new(games: Vec<Value>) -> Self {
        let mut rows = Vec::with_capacity(games.len());
        let mut ids = HashMap::with_capacity(games.len());
        for mut game in games {
            if text(&game["name"]).is_empty() {
                continue;
            }
            if let Some(key) = identifier(&game["id"]) {
                game["id"] = Value::String(key.clone());
                ids.insert(key, rows.len());
            }
            rows.push(Entry::new(game));
        }

        // Les alias partagés entre plusieurs jeux sont ambigus. Une seconde
        // passe donne systématiquement la priorité au nom officiel du jeu.
        let mut titles = HashMap::<String, Option<usize>>::with_capacity(rows.len());
        for (i, row) in rows.iter().enumerate() {
            for alias in strings(&row.game["aliases"]) {
                let key = title_key(alias);
                let found = titles.entry(key).or_insert(Some(i));
                if found.is_some_and(|j| rows[j].game["name"] != row.game["name"]) {
                    *found = None;
                }
            }
        }
        for (i, row) in rows.iter().enumerate() {
            titles.insert(title_key(text(&row.game["name"])), Some(i));
        }
        Self { rows, ids, titles }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    fn lookup(&self, id: &str) -> Option<&Entry> {
        self.rows.get(*self.ids.get(id)?)
    }

    pub fn game(&self, id: &str) -> Option<&Value> {
        self.lookup(id).map(|row| &row.game)
    }

    pub fn known_names(&self, wanted: &HashSet<String>) -> HashMap<String, String> {
        wanted
            .iter()
            .filter_map(|key| {
                let at = (*self.titles.get(key)?)?;
                let name = text(&self.rows[at].game["name"]);
                Some((key.clone(), name.to_owned()))
            })
            .collect()
    }

    /// Reconnaissance d’une icône de fiche manuelle. Le nom du jeu l’emporte
    /// sur le chemin, puis le chemin entier sur le nom de fichier. À égalité,
    /// aucune icône n’est attribuée plutôt que d’afficher celle d’un autre jeu.
    pub fn closest(&self, request: &Value) -> Option<&Value> {
        let title = folded(text(&request["name"]));
        let path = text(&request["exe"]).replace('\\', "/");
        let leaf = path.rsplit('/').next().unwrap_or_default();
        let mut winner = None;
        let mut rank = (false, 0, false);
        for row in &self.rows {
            let by_title = !title.is_empty() && title == row.title;
            let file_score = strings(&row.game["executables"])
                .map(|file| {
                    if path.is_empty() {
                        return 0;
                    }
                    if file.replace('\\', "/").eq_ignore_ascii_case(&path) {
                        return 2;
                    }
                    if file
                        .rsplit(['/', '\\'])
                        .next()
                        .is_some_and(|s| s.eq_ignore_ascii_case(leaf))
                    {
                        return 1;
                    }
                    0
                })
                .max()
                .unwrap_or(0);
            if file_score == 0 && !by_title {
                continue;
            }
            let preferred = text(&row.game["preferred_executable"]).replace('\\', "/");
            let score = (
                by_title,
                file_score,
                !path.is_empty() && preferred.eq_ignore_ascii_case(&path),
            );
            match score.cmp(&rank) {
                std::cmp::Ordering::Greater => {
                    winner = Some(&row.game);
                    rank = score;
                }
                std::cmp::Ordering::Equal => winner = None,
                std::cmp::Ordering::Less => {}
            }
        }
        winner
    }

    /// Compléter une activité récente à partir de la fiche actuelle sans
    /// remplacer les options choisies au lancement. Si le jeu n’existe plus,
    /// afficher les informations locales du dernier lancement.
    fn recent(&self, saved: &Value, favorites: &[String]) -> Value {
        let id = text(&saved["id"]);
        let mut card = self.game(id).map_or_else(
            || {
                json!({
                    "id": id, "name": saved["name"].as_str().unwrap_or("?"),
                    "exe": saved["exe"], "steam": saved["steam"],
                    "icon": saved["icon"], "portrait": saved["portrait"], "banner": saved["banner"],
                    "fav": favorites.iter().any(|key| key == id)
                })
            },
            |game| artwork::card(game, favorites),
        );
        let method = saved["method"].as_str().unwrap_or("rpc");
        if method == "process" && !text(&saved["exe"]).is_empty() {
            card["exe"] = saved["exe"].clone();
        }
        card["hasExe"] = json!(!text(&card["exe"]).is_empty());
        card["method"] = json!(method);
        card["durationMinutes"] = json!(saved["durationMinutes"].as_u64().unwrap_or_default());
        card["stopAt"] = saved["stopAt"].clone();
        card["visibleWindow"] = json!(saved["visibleWindow"] == true);
        card
    }

    pub fn search(&self, args: &[Value], favorites: &[String], recents: &[Value]) -> Value {
        let request = Query::parse(args);
        if request.tab == "recents" {
            let cards: Vec<_> = recents
                .iter()
                .map(|saved| self.recent(saved, favorites))
                .filter(|card| folded(text(&card["name"])).contains(&request.term))
                .collect();
            return request.page(cards.into_iter());
        }

        // La première page du catalogue complet ne nécessite ni tri ni
        // copie des milliers de fiches suivantes.
        let make_card = |entry: &Entry| artwork::card(&entry.game, favorites);
        if request.tab != "favorites" && request.term.is_empty() {
            return request.page(self.rows.iter().map(make_card));
        }
        let matches = |entry: &&Entry| entry.search.contains(&request.term);
        let mut hits: Vec<_> = if request.tab == "favorites" {
            favorites
                .iter()
                .filter_map(|id| self.lookup(id))
                .filter(matches)
                .collect()
        } else {
            self.rows.iter().filter(matches).collect()
        };
        hits.sort_by(|left, right| left.rank(&request.term).cmp(&right.rank(&request.term)));
        request.page(hits.into_iter().map(make_card))
    }
}

struct Query<'a> {
    tab: &'a str,
    term: String,
    offset: usize,
    limit: usize,
}

impl<'a> Query<'a> {
    fn parse(args: &'a [Value]) -> Self {
        let arg = |i| args.get(i).unwrap_or(&Value::Null);
        let limit = arg(3).as_i64().filter(|n| *n != 0).unwrap_or(60);
        Self {
            tab: text(arg(1)),
            term: folded(text(arg(0))),
            offset: arg(2).as_u64().unwrap_or(0) as usize,
            limit: limit.clamp(1, 120) as usize,
        }
    }

    fn page(&self, results: impl ExactSizeIterator<Item = Value>) -> Value {
        let total = results.len();
        let rows: Vec<_> = results.skip(self.offset).take(self.limit).collect();
        json!({
            "items": rows,
            "total": total,
            "hasMore": self.offset.saturating_add(self.limit) < total
        })
    }
}
