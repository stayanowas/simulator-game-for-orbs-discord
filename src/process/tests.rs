//! Tests isolés des options et du gestionnaire. Les seules sessions exécutées
//! sont des copies du programme de test dans un dossier temporaire unique.

use super::{Sessions, Timer, options, session::has_visible_window};
use chrono::{Local, TimeZone, Utc};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[test]
fn accepts_only_relative_exes_and_rejects_windows_device_names() {
    for name in [
        "",
        ".exe",
        "../test.exe",
        "./test.exe",
        "bin/../test.exe",
        "test.cmd",
        "C:/test.exe",
        r"\\server\test.exe",
        "/test.exe",
        "CON.exe",
        "win64/AuX.txt.exe",
        "com1.exe",
        "lpt².exe",
        "CONIN$.exe",
        "PRN/test.exe",
        "test.exe:stream",
        "foo./test.exe",
        "foo /test.exe",
        "a//b.exe",
        "test?.exe",
        "bin/\ntest.exe",
    ] {
        assert!(options(&json!({"exe":name})).is_err(), "{name:?}");
    }
    let long = format!("{}.exe", "x".repeat(237));
    assert!(options(&json!({"exe":long})).is_err());
    assert_eq!(
        options(&json!({"exe":r"bin\OrbsSessionTest.EXE", "durationMinutes":"1440"})).unwrap(),
        json!({"exe":"bin/OrbsSessionTest.EXE","durationMinutes":1440})
    );
}

#[test]
fn presets_store_the_choice_without_a_fixed_deadline() {
    let source = json!({"exe":"test.exe", "stopAt":"07:30", "deadline":42});
    assert_eq!(
        options(&source).unwrap(),
        json!({"exe":"test.exe","stopAt":"07:30","durationMinutes":0})
    );
    for minutes in [
        json!(-1),
        json!(1.25),
        json!(1441),
        json!("1441"),
        json!(false),
        json!("NaN"),
        Value::Null,
    ] {
        assert!(options(&json!({"exe":"test.exe","durationMinutes":minutes})).is_err());
    }
    for clock in ["7:30", "24:00", "12:60", "12:34:56", " 09:00"] {
        assert!(Timer::parse(&json!({"stopAt":clock})).is_err(), "{clock}");
    }
    assert!(Timer::parse(&json!({"stopAt":42})).is_err());
    assert!(Timer::parse(&json!({"stopAt":"12:30","durationMinutes":5})).is_err());
    assert_eq!(
        options(&json!({"exe":"test.exe","durationMinutes":"","stopAt":null})).unwrap(),
        json!({"exe":"test.exe","durationMinutes":0})
    );
}

#[test]
fn clock_targets_the_next_occurrence_in_local_time() {
    let now = Local
        .with_ymd_and_hms(2026, 2, 10, 23, 58, 42)
        .single()
        .unwrap();
    for (time, expected) in [
        ("23:59", "2026-02-10 23:59:00"),
        ("00:00", "2026-02-11 00:00:00"),
        ("23:58", "2026-02-11 23:58:00"),
    ] {
        let clock = Timer::parse(&json!({"stopAt":time})).unwrap();
        let end = clock.end(now).unwrap().unwrap().with_timezone(&Local);
        assert_eq!(end.format("%F %T").to_string(), expected);
    }
    let delay = Timer::parse(&json!({"durationMinutes":5})).unwrap();
    assert_eq!(
        delay.end(now).unwrap().unwrap().timestamp(),
        now.timestamp() + 300
    );
    assert_eq!(
        Timer::parse(&json!({"durationMinutes":0}))
            .unwrap()
            .end(now)
            .unwrap(),
        None
    );
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = env::temp_dir().join(format!("orbs-session-test-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn session(&self, id: &str) -> PathBuf {
        self.0.join("sessions").join(id)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Le gestionnaire doit supprimer lui-même ses sous-dossiers. Seuls
        // les répertoires déjà vides peuvent être retirés par le test.
        let _ = fs::remove_dir(self.0.join("sessions"));
        let _ = fs::remove_dir(&self.0);
    }
}

fn dummy(sessions: &Sessions) -> Value {
    sessions
        .start(
            json!({"exe":"bin/OrbsSessionTest.exe","durationMinutes":5,"visibleWindow":false}),
            json!({"show_fake_window":false}),
        )
        .unwrap()
}

#[test]
#[ignore = "Ouvre brièvement une fenêtre sur un bureau Windows interactif"]
fn fresh_profile_shows_session_window_unless_disabled() {
    let scratch = Scratch::new();
    let mut profile = crate::store::Store::new(scratch.0.clone());
    let sessions = Sessions::new(scratch.0.clone()).unwrap();

    // Profil neuf, option désactivée puis réactivée, et choix par lancement.
    for (setting, choice, visible) in [
        (None, None, true),
        (Some(false), None, false),
        (Some(true), None, true),
        (Some(false), Some(true), true),
        (Some(true), Some(false), false),
    ] {
        if let Some(setting) = setting {
            profile.settings["show_fake_window"] = json!(setting);
        }
        let mut request = json!({"exe":"OrbsWindowTest.exe"});
        if let Some(choice) = choice {
            request["visibleWindow"] = json!(choice);
        }
        let session = sessions.start(request, profile.settings.clone()).unwrap();
        let id = session["instanceId"].as_str().unwrap();
        let pid = u32::try_from(session["pid"].as_u64().unwrap()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(if visible { 10 } else { 1 });
        loop {
            if has_visible_window(pid).unwrap() {
                assert!(visible, "Une fenêtre apparaît malgré la désactivation");
                break;
            }
            if Instant::now() >= deadline {
                assert!(!visible, "La fenêtre de session ne s’est pas affichée");
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(session["visibleWindow"], visible);
        let current = sessions.active();
        assert_eq!(current[0]["windowReady"], json!(visible.then_some(true)));
        assert_eq!(sessions.stop(Some(id)).unwrap(), 1);
        assert!(!scratch.session(id).exists());
    }
}

#[test]
fn timers_are_independent_and_expire_without_refresh() {
    let scratch = Scratch::new();
    let sessions = Sessions::new(scratch.0.clone()).unwrap();
    let first = dummy(&sessions);
    let second = dummy(&sessions);
    let id = first["instanceId"].as_str().unwrap();
    let other = second["instanceId"].as_str().unwrap();
    let first_dir = scratch.session(id);
    assert_ne!(id, other);
    assert_ne!(first["pid"], second["pid"]);
    assert_eq!(first["gameId"], second["gameId"]);
    assert_eq!(first["visibleWindow"], false);
    assert_eq!(first.get("windowReady"), Some(&Value::Null));
    assert!(first_dir.join("bin/OrbsSessionTest.exe").is_file());
    assert_eq!(sessions.active().len(), 2);

    let before = Utc::now().timestamp();
    sessions
        .schedule(id, &json!({"durationMinutes":7}))
        .unwrap();
    let deadline = sessions.active()[0]["deadline"].as_i64().unwrap();
    assert!((before..=Utc::now().timestamp()).contains(&(deadline - 420)));
    assert!(sessions.schedule(id, &json!({"stopAt":"25:00"})).is_err());
    assert_eq!(sessions.active()[0]["deadline"], deadline);

    let clock = (Local::now() + chrono::Duration::minutes(10))
        .format("%H:%M")
        .to_string();
    sessions.schedule(id, &json!({"stopAt":clock})).unwrap();
    let timed = sessions.active();
    assert_eq!(timed[0]["stopAt"], clock);
    assert_eq!(timed[0]["durationMinutes"], 0);
    sessions
        .schedule(id, &json!({"durationMinutes":0}))
        .unwrap();
    let active = sessions.active();
    assert!(active[0]["deadline"].is_null());
    assert!(active[0]["stopAt"].is_null());
    assert_eq!(active[1]["deadline"], second["deadline"]);

    // Accélérer la première échéance sans contourner la boucle de surveillance.
    // Ne pas appeler active() pendant l’attente car elle peut purger la liste.
    sessions
        .apply(|pool| {
            pool.items[0].end = Some(Utc::now() + chrono::Duration::milliseconds(100));
        })
        .unwrap();
    let timeout = Instant::now() + Duration::from_secs(5);
    while first_dir.exists() {
        assert!(
            Instant::now() < timeout,
            "Le minuteur n’a pas libéré son dossier"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let remaining = sessions.active();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["instanceId"], other);
    assert!(
        sessions
            .schedule(id, &json!({"durationMinutes":1}))
            .is_err()
    );
    assert_eq!(sessions.stop(Some(id)).unwrap(), 0);
    assert_eq!(sessions.stop(Some(other)).unwrap(), 1);
    assert_eq!(sessions.stop(None).unwrap(), 0);
    assert!(!scratch.session(other).exists());
}

#[test]
fn stop_all_and_shutdown_release_session_directories() {
    let scratch = Scratch::new();
    let sessions = Sessions::new(scratch.0.clone()).unwrap();
    dummy(&sessions);
    dummy(&sessions);
    assert_eq!(sessions.stop(None).unwrap(), 2);
    assert!(sessions.active().is_empty());
    let last = dummy(&sessions);
    let path = scratch.session(last["instanceId"].as_str().unwrap());
    assert!(path.exists());
    drop(sessions);
    assert!(!path.exists());
    assert_eq!(fs::read_dir(scratch.0.join("sessions")).unwrap().count(), 0);
}
