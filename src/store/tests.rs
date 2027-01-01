use super::*;
use std::fs;

struct Profile(PathBuf);

impl Profile {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("orbs-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn open(&self) -> Store {
        Store::new(self.0.clone())
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn session_window_defaults_to_visible_but_respects_saved_choices() {
    let dir = Profile::new();
    assert_eq!(dir.open().settings["show_fake_window"], true);
    write_json(&dir.0, SETTINGS, &json!({"lang":"en"})).unwrap();
    let mut store = dir.open();
    assert_eq!(store.settings["show_fake_window"], true);
    for enabled in [false, true] {
        let result = store.apply_settings(
            &json!({"show_fake_window":enabled}),
            |_| panic!("unexpected startup change"),
            || false,
        );
        assert_eq!(result["ok"], true);
        assert_eq!(dir.open().settings["show_fake_window"], enabled);
    }
}

#[test]
fn legacy_ids_survive_bom_duplicates_and_invalid_rows() {
    let dir = Profile::new();
    fs::write(dir.0.join(SETTINGS), "{").unwrap();
    fs::write(dir.0.join(FAVORITES), "\u{feff}[42,\"42\",false,0,{},null]").unwrap();
    let raw = json!([null, {"id": 8, "appId": 123456789012345678u64}, {"id":""}]);
    write_json(&dir.0, PRESETS, &raw).unwrap();
    let mut store = dir.open();
    assert_eq!(
        store.presets,
        [json!({"id":"8","appId":"123456789012345678"})]
    );
    assert_eq!(store.favorites, ["42", "0"]);
    assert_eq!(store.settings["lang"], "fr");
    assert_eq!(store.toggle_favorite("43")["fav"], true);
    assert_eq!(store.toggle_favorite("0")["fav"], false);
    assert_eq!(dir.open().favorites, ["43", "42"]);
}

#[test]
fn partial_settings_validate_each_field_and_dimension() {
    let dir = Profile::new();
    let bad = json!({
        "lang":"en", "auto_refresh":0, "playtime_hours":true, "onboarded":1,
        "extra":7, "window":{"width":1440, "height":200.5}
    });
    write_json(&dir.0, SETTINGS, &bad).unwrap();
    let mut store = dir.open();
    assert_eq!(store.settings["window"], json!({"width":1440,"height":820}));
    assert_eq!(store.settings["lang"], "en");
    assert_eq!(store.settings["auto_refresh"], true);
    assert_eq!(store.settings["playtime_hours"], 0);
    assert_eq!(store.settings["onboarded"], false);
    assert!(store.settings.get("extra").is_none());
    let patch = json!({"window":{"height":901},"lang":"invalid","playtime_hours":100000});
    let result = store.apply_settings(&patch, |_| panic!("unexpected startup change"), || false);
    assert_eq!(result["ok"], true);
    assert_eq!(store.settings["lang"], "en");
    assert_eq!(store.settings["window"], json!({"width":1440,"height":901}));
    assert_eq!(store.settings["playtime_hours"], 87_600);
    assert_eq!(store.save_window_size(900, 850)["ok"], true);
    assert_eq!(
        dir.open().settings["window"],
        json!({"width":960,"height":850})
    );
}

#[test]
fn denied_startup_rolls_back_the_previous_settings() {
    let dir = Profile::new();
    let mut store = dir.open();
    let original = store.settings.clone();
    let denied = store.apply_settings(
        &json!({"start_with_windows":true, "lang":"en"}),
        |enabled| {
            assert!(enabled);
            Err(io::ErrorKind::PermissionDenied.into())
        },
        || panic!("settings were rejected"),
    );
    assert_eq!(denied["code"], "save_failed");
    assert_eq!(dir.open().settings, original);
    assert_eq!(store.settings, original);
}

#[test]
fn presets_validate_clock_and_restore_options() {
    let dir = Profile::new();
    let mut store = dir.open();
    assert_eq!(
        store.save_preset(&json!({"name":"A","appId":"invalid"}))["code"],
        "invalid_id"
    );
    assert_eq!(
        store.save_preset(&json!({"method":"unsupported","name":"B"}))["code"],
        "invalid_method"
    );
    let rpc = store.save_preset(&json!({"id":"one","name":" A ", "appId":"12345"}));
    assert_eq!(rpc["preset"]["method"], "rpc");
    let options =
        json!({"name":"A","id":"two","method":"process","exe":"bin/game.exe","durationMinutes":20});
    let duration = store.save_preset(&options);
    assert_eq!(duration["preset"]["appId"], "");
    assert_eq!(duration["preset"]["durationMinutes"], 20);
    let mut changed = options;
    changed["stopAt"] = json!("21:45");
    assert_eq!(store.save_preset(&changed)["code"], "invalid_process");
    changed["durationMinutes"] = json!(0);
    let clock = store.save_preset(&changed);
    assert_eq!(clock["preset"]["stopAt"], "21:45");
    assert_eq!(clock["preset"]["durationMinutes"], 0);
    assert_eq!(dir.open().presets, store.presets);
    assert_eq!(store.presets.len(), 2);
    assert_eq!(store.delete_preset("two")["ok"], true);
    assert_eq!(dir.open().presets, [rpc["preset"].clone()]);
}

#[test]
fn recent_titles_are_bounded_and_clear_independently() {
    let dir = Profile::new();
    let mut store = dir.open();
    store.toggle_favorite("8");
    let sample: Vec<_> = (0..32).map(|id| json!({"id":id})).collect();
    save_json(&dir.0, HISTORY, &sample).unwrap();
    let mut store = dir.open();
    assert_eq!(store.recents.len(), 24);
    assert!(store.remember(&json!({"id":"10", "name":"New"})));
    let saved = dir.open().recents;
    assert_eq!(saved.len(), 24);
    assert_eq!(saved[0]["name"], "New");
    assert_eq!(saved.iter().filter(|r| r["id"] == "10").count(), 1);
    assert_eq!(store.clear_history()["ok"], true);
    assert!(dir.open().recents.is_empty());
    assert_eq!(dir.open().favorites, ["8"]);
}

#[test]
fn rejected_changes_keep_memory_and_existing_files() {
    let dir = Profile::new();
    let mut store = dir.open();
    assert_eq!(store.toggle_favorite("a")["ok"], true);
    store.save_preset(&json!({"id":"saved","name":"A","appId":"12345"}));
    let interrupted = replace_file(
        &dir.0,
        FAVORITES,
        |_| Err(io::ErrorKind::Interrupted.into()),
    );
    assert!(interrupted.is_err());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    store.dir = dir.0.join(FAVORITES);
    assert_eq!(store.toggle_favorite("b")["ok"], false);
    assert_eq!(store.delete_preset("saved")["code"], "save_failed");
    assert_eq!(store.save_window_size(1230, 800)["ok"], false);
    assert!(!store.remember(&json!({"id":"b"})));
    let original = dir.open();
    assert_eq!(original.favorites, ["a"]);
    assert_eq!(store.favorites, original.favorites);
    assert_eq!(store.presets, original.presets);
    assert_eq!(store.recents, original.recents);
    assert_eq!(store.settings, original.settings);
}

#[test]
fn studio_validates_preferences() {
    let dir = Profile::new();
    let mut store = dir.open();
    let changes =
        json!({"close_to_tray":false,"lang":"pl","eco":true,"tone":"#ba1100","depth":74,"direction":300,"ears":false});
    store.save_settings(&changes);
    store.save_settings(&json!({"lang":"invalid","depth":999,"tone":"red","direction":-1}));
    let restored = dir.open();
    for (field, value) in changes.as_object().unwrap() {
        assert_eq!(&restored.settings[field], value);
    }
}
