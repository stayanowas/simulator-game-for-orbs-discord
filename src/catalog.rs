//! Façade du catalogue. Un seul chargement peut avoir lieu à la fois.
//! Les recherches lisent une version immuable de l’index. Le téléchargement,
//! la lecture du disque et le tri s’effectuent sans bloquer ces recherches.
mod steam;
pub use steam::steam;
mod artwork;
mod index;
mod source;
#[cfg(test)]
mod tests;

pub use artwork::session_icon;
use index::Index;
pub(crate) use index::title_key;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    thread,
};

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default().trim()
}

fn strings(array: &Value) -> impl Iterator<Item = &str> {
    array
        .as_array()
        .into_iter()
        .flatten()
        .map(text)
        .filter(|s| !s.is_empty())
}

#[derive(Default)]
struct Library {
    current: Arc<Index>,
    source: Option<&'static str>,
    loading: bool,
    progress: f64,
    warning: Option<String>,
}

impl Library {
    fn begin(&mut self) -> bool {
        if self.loading {
            return false;
        }
        self.loading = true;
        self.progress = 0.0;
        self.warning = None;
        true
    }

    fn fail(&mut self, reason: &str) {
        self.loading = false;
        let fallback = if self.current.len() == 0 {
            self.progress = 0.0;
            "aucun cache local"
        } else {
            self.progress = 1.0;
            "catalogue local utilisé"
        };
        self.warning = Some(format!("Mise à jour impossible ({reason}), {fallback}."));
    }
}

struct Shared {
    directory: PathBuf,
    library: Mutex<Library>,
    lookups: Mutex<HashMap<String, Value>>,
}

/// Les services de recherche, de quêtes et de résolution d’identifiant
/// reçoivent chacun une référence au même catalogue.
#[derive(Clone)]
pub struct Catalog(Arc<Shared>);

impl Catalog {
    fn empty(directory: PathBuf) -> Self {
        Self(Arc::new(Shared {
            directory,
            library: Mutex::default(),
            lookups: Mutex::default(),
        }))
    }

    pub fn new(data_dir: PathBuf, auto_refresh: bool) -> Self {
        let catalog = Self::empty(data_dir);
        catalog.start(false, auto_refresh);
        catalog
    }

    fn library(&self) -> MutexGuard<'_, Library> {
        self.0.library.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn snapshot(&self) -> Arc<Index> {
        Arc::clone(&self.library().current)
    }

    fn lookups(&self) -> MutexGuard<'_, HashMap<String, Value>> {
        self.0.lookups.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub fn refresh(&self) -> Value {
        self.start(true, true)
    }

    fn start(&self, force: bool, auto_refresh: bool) -> Value {
        if !self.library().begin() {
            return json!({"ok":true,"already":true});
        }
        let worker = self.clone();
        let launch = thread::Builder::new()
            .name("catalogue".to_owned())
            .spawn(move || worker.load(force, auto_refresh));
        if let Err(error) = launch {
            self.library().fail(&error.to_string());
            return json!({"ok":false,"code":"catalogue_unavailable"});
        }
        json!({"ok":true})
    }

    fn load(&self, force: bool, auto_refresh: bool) {
        let dir = &self.0.directory;
        // Même une copie ancienne est immédiatement consultable. La prochaine
        // synchronisation la remplacera uniquement si la réponse est utilisable.
        if self.snapshot().len() == 0
            && let Some(cache) = source::Snapshot::discover(dir)
        {
            let update = force || (auto_refresh && !cache.fresh);
            self.install(cache.games, "cache", update, None);
            if !update {
                return;
            }
        }
        match source::download(|fraction| self.library().progress = fraction) {
            Ok(games) => {
                let warning = source::write_cache(dir, &games)
                    .err()
                    .map(|error| format!("Échec de l’écriture du cache ({error})."));
                self.install(games, "api", false, warning);
            }
            Err(error) => self.library().fail(&error.to_string()),
        }
    }

    /// Préparer l’index avant de verrouiller la bibliothèque, puis libérer
    /// l’ancienne version une fois le verrou rendu.
    fn install(
        &self,
        games: Vec<Value>,
        source: &'static str,
        loading: bool,
        warning: Option<String>,
    ) {
        let ready = Library {
            current: Arc::new(Index::new(games)),
            source: Some(source),
            loading,
            progress: if loading { 0.0 } else { 1.0 },
            warning,
        };
        let old = std::mem::replace(&mut *self.library(), ready);
        drop(old);
    }

    pub fn state(&self) -> Value {
        let status = self.library();
        let count = status.current.len();
        let state = match (status.loading, count) {
            (true, _) => "loading",
            (false, 0) => "error",
            _ => "ready",
        };
        json!({
            "state": state, "count": count, "source": status.source,
            "progress": status.progress, "error": status.warning
        })
    }

    pub fn game(&self, id: &str) -> Option<Value> {
        self.snapshot().game(id).cloned()
    }

    pub fn item(&self, game: &Value, favorites: &[String]) -> Value {
        artwork::card(game, favorites)
    }

    pub fn search(&self, args: &[Value], favorites: &[String], recents: &[Value]) -> Value {
        self.snapshot().search(args, favorites, recents)
    }

    pub(crate) fn exact_titles(&self, keys: &HashSet<String>) -> HashMap<String, String> {
        self.snapshot().known_names(keys)
    }

    pub fn session_icon_url(&self, payload: &Value, game: Option<&Value>) -> Option<String> {
        for item in game.into_iter().chain(std::iter::once(payload)) {
            if let Some(url) = artwork::canonical(text(&item["icon"])) {
                return Some(url);
            }
        }
        if game.is_some() {
            return None;
        }
        let library = self.snapshot();
        let matched = library.closest(payload)?;
        artwork::canonical(&artwork::icon(matched, 128)?)
    }

    /// Une recherche par identifiant consulte d’abord l’index, puis le cache
    /// temporaire. Une panne réseau ne crée aucune entrée négative permanente.
    pub fn resolve(&self, id: &str) -> Value {
        let id = id.trim();
        let missing = || json!({"ok":true, "found":false});
        if !source::valid_id(id) {
            return missing();
        }
        if let Some(game) = self.snapshot().game(id) {
            return artwork::summary(game);
        }
        if let Some(saved) = self.lookups().get(id) {
            return saved.clone();
        }
        let Some(info) = source::public_app(id) else {
            return missing();
        };
        let mut cache = self.lookups();
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(id.to_owned(), info.clone());
        info
    }
}

#[cfg(test)]
pub(crate) fn test_catalog(games: Vec<Value>) -> Catalog {
    let catalog = Catalog::empty(PathBuf::new());
    catalog.install(games, "cache", false, None);
    catalog
}
