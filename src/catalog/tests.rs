use super::*;
use std::fs;

const ID: &str = "123456789012345678";
const ICON: &str = "0123456789abcdef0123456789abcdef";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("orbs-library-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn legacy_cache_migrates_without_new_network_requests() {
    let dir = Scratch::new();
    let legacy = dir.0.join("DiscordFakeGame");
    let current = dir.0.join("Orbs");
    fs::create_dir(&legacy).unwrap();
    let old = json!({"version":3,"fetched_at":1,"games":[null,{"id":7,"name":"Été"}]});
    let file = legacy.join(source::FILE);
    fs::write(&file, format!("\u{feff}{old}")).unwrap();
    let cache = source::Snapshot::discover(&current).unwrap();
    assert!(!cache.fresh);
    assert_eq!(cache.games.len(), 1);
    assert_eq!(cache.games[0]["name"], "Été");
    assert!(!current.exists());
    source::write_cache(&legacy, &cache.games).unwrap();
    assert!(source::Snapshot::discover(&current).unwrap().fresh);
    assert_eq!(source::Snapshot::read(&current).unwrap().games, cache.games);
    let catalog = Catalog::empty(current);
    catalog.load(false, true);
    assert_eq!(catalog.state()["source"], "cache");
    assert_eq!(catalog.game("7").unwrap()["id"], "7");
}

#[test]
fn disabled_refresh_keeps_the_older_catalogue() {
    let dir = Scratch::new();
    let cached = json!({"version":3,"fetched_at":1,"games":[{"id":"7","name":"Exemple"}]});
    fs::write(dir.0.join(source::FILE), cached.to_string()).unwrap();
    let catalog = Catalog::empty(dir.0.clone());
    catalog.load(false, false);
    assert_eq!(catalog.state()["source"], "cache");
    assert!(catalog.state()["error"].is_null());
    assert_eq!(catalog.game("7").unwrap()["name"], "Exemple");
}

#[test]
fn update_keeps_the_last_library_available_and_rejects_concurrent_requests() {
    let catalog = test_catalog(vec![json!({"id":"1","name":"First"})]);
    let previous = catalog.snapshot();
    assert!(catalog.library().begin());
    assert_eq!(catalog.refresh()["already"], true);
    assert_eq!(catalog.state()["state"], "loading");
    assert_eq!(catalog.state()["count"], 1);
    catalog.library().fail("offline");
    assert_eq!(catalog.state()["state"], "ready");
    assert!(catalog.state()["error"].is_string());
    catalog.install(vec![json!({"id":"2","name":"Next"})], "api", false, None);
    assert!(catalog.game("1").is_none());
    assert_eq!(previous.game("1").unwrap()["name"], "First");
    assert_eq!(catalog.game("2").unwrap()["name"], "Next");
    assert_eq!(catalog.state()["progress"], 1.0);
    assert!(catalog.state()["error"].is_null());
}

#[test]
fn reader_limits_even_unannounced_json_and_preserves_utf8() {
    let raw = "\u{feff}[\"Été\"]".as_bytes();
    let accepted = source::read_json(raw, raw.len(), None, |_| {}).unwrap();
    assert_eq!(accepted, json!(["Été"]));
    assert!(source::read_json(raw, raw.len() - 1, Some(1), |_| {}).is_err());
    assert!(source::read_json(&b"bad json"[..], 1024, None, |_| {}).is_err());
}

#[test]
fn catalog_maps_windows_priorities_and_external_artwork() {
    let raw = json!({
        "name":" Exemple ", "id":123456789012345678u64, "aliases":["Nom",null,"  "],
        "third_party_skus":[{"distributor":"steam","id":420}],"icon_hash":ICON,
        "executables":[
            {"name":"go.exe","is_launcher":true},{"name":"unix","os":"linux"},
            {"name":">javaw.exe"},{"name":"bin/game.exe","os":"win32"},{"name":"bin/game.exe"}
        ]
    });
    let row = source::parse_game(&raw).unwrap();
    assert_eq!(row["name"], "Exemple");
    assert_eq!(row["id"], ID);
    assert_eq!(row["aliases"], json!(["Nom"]));
    assert_eq!(row["executables"], json!(["bin/game.exe", "go.exe"]));
    assert_eq!(row["preferred_executable"], "bin/game.exe");
    let catalog = test_catalog(vec![row]);
    let public = catalog.resolve(ID);
    assert_eq!(public["found"], true);
    assert!(
        public["banner"]
            .as_str()
            .unwrap()
            .ends_with("/420/header.jpg")
    );
    assert_eq!(catalog.resolve("invalid/id")["found"], false);
    assert!(source::parse_game(&json!({"name":" "})).is_none());
}

#[test]
fn cached_icons_are_validated_without_relying_on_the_network() {
    let raw = include_bytes!("../../web/assets/icon-256.png");
    let dir = Scratch::new();
    let icons = dir.0.join("icons");
    fs::create_dir(&icons).unwrap();
    fs::write(icons.join(format!("{ID}-{ICON}.png")), raw).unwrap();
    let base = "https://cdn.discordapp.com/app-icons/";
    let url = format!("{base}{ID}/{ICON}.png?size=256");
    assert_eq!(session_icon(&url, &dir.0).as_deref(), Some(raw.as_slice()));
    for wrong in [
        format!("https://example.org/{ID}/{ICON}.png"),
        format!("{base}../{ID}/{ICON}.png"),
        format!("{url}&redirect=1"),
        format!("{base}{ID}/{ICON}.png/extra"),
        format!("{base}{ID}/{ICON}.png?size="),
    ] {
        assert!(artwork::icon_key(&wrong).is_none());
    }
    let mut excessive = raw.to_vec();
    excessive[16..20].copy_from_slice(&513u32.to_be_bytes());
    assert!(artwork::read_png(excessive.as_slice()).is_none());
    assert!(artwork::read_png(&raw[..48]).is_none());
    assert!(artwork::read_png(std::io::repeat(0)).is_none());
}

#[test]
fn matching_shared_executables_needs_an_unambiguous_game() {
    let entries = vec![
        json!({"id":ID,"name":"Été","executables":["game.exe", "x64/unique.exe"],"icon":ICON}),
        json!({"id":"223456789012345678","name":"Autre","executables":["game.exe"],"icon":ICON}),
    ];
    let icon = artwork::icon(&entries[0], 128);
    let catalog = test_catalog(entries);
    let mut options = json!({"name":"Manuel","exe":"game.exe"});
    assert_eq!(catalog.session_icon_url(&options, None), None);
    options["name"] = json!("ete");
    assert_eq!(catalog.session_icon_url(&options, None), icon);
    options["name"] = json!("Inconnu");
    options["exe"] = json!(r"bin\UNIQUE.EXE");
    assert_eq!(catalog.session_icon_url(&options, None), icon);
    options["icon"] = json!(icon);
    let card = catalog.item(&catalog.game("223456789012345678").unwrap(), &[]);
    assert_eq!(
        catalog.session_icon_url(&options, Some(&card)).unwrap(),
        card["icon"]
    );
}

#[test]
fn official_titles_win_over_aliases_and_ambiguous_names_stay_unresolved() {
    let entries = vec![
        json!({"name":"Été","aliases":["Double","Autre","Solo"]}),
        json!({"name":"Autre","aliases":["Double"]}),
    ];
    let catalog = test_catalog(entries);
    let keys = ["double", "autre", "solo", "ÉTÉ®"].map(title_key);
    let found = catalog.exact_titles(&HashSet::from(keys));
    assert_eq!(found["autre"], "Autre");
    assert_eq!(found["ete"], "Été");
    assert_eq!(found["solo"], "Été");
    assert!(!found.contains_key("double"));
    assert_eq!(title_key("D’Été™   2"), "d'ete 2");
}

#[test]
fn results_preserve_ranking_and_recent_timer_overrides() {
    let catalog = test_catalog(vec![
        json!({"id":"1","name":"Autre","aliases":["Été"],"preferred_executable":"jeu.exe"}),
        json!({"id":"2","name":"Été indien"}),
        json!({"id":"3","name":"ÉTÉ"}),
    ]);
    let result = catalog.search(&[json!("ete"), json!("all"), json!(1), json!(1)], &[], &[]);
    assert_eq!(result["total"], 3);
    assert_eq!(result["hasMore"], true);
    assert_eq!(result["items"][0]["id"], "2");
    let recent = [
        json!({"id":"1","method":"process","exe":"alt.exe","durationMinutes":4,"visibleWindow":true}),
        json!({"id":"missing","name":"Ancien","method":"process","stopAt":"21:45","exe":"saved.exe"}),
    ];
    let items = catalog.search(&[json!(""), json!("recents")], &["1".into()], &recent);
    let first = &items["items"][0];
    assert_eq!(first["fav"], true);
    assert_eq!(first["exe"], "alt.exe");
    assert_eq!(first["visibleWindow"], true);
    assert_eq!(first["durationMinutes"], 4);
    assert_eq!(items["items"][1]["name"], "Ancien");
    assert_eq!(items["items"][1]["stopAt"], "21:45");
    let end = catalog.search(&[json!(""), json!("all"), json!(u64::MAX)], &[], &[]);
    assert_eq!(end["hasMore"], false);
    assert_eq!(end["items"], json!([]));
}
