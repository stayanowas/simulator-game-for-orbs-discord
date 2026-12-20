use super::{game_names, quest_content};
use crate::catalog::{Catalog, test_catalog};
use serde_json::json;

const JEUX: [&str; 4] = [
    "ARK: Survival Ascended",
    "Path of Exile 2",
    "Roblox",
    "Arknights: Endfield",
];

#[test]
fn regroupe_les_experiences_roblox_sans_modifier_les_autres_titres() {
    let cartes = [
        "Joue à Build a Bakery sur ROBLOX pendant 15 minutes.",
        "Play Hades II for 15 minutes.",
        "Play Roblox: Example for 15 minutes.",
        "Joue à Roblox pendant 15 minutes.",
        "Joue à MyRobloxGame pendant 15 minutes.",
    ];
    let catalogue = test_catalog(vec![
        json!({"name":"ROBLOX"}),
        json!({"name":"Roblox: Example"}),
    ]);
    assert_eq!(
        game_names(&cartes, &catalogue),
        ["Roblox", "Hades II", "MyRobloxGame"]
    );
    assert_eq!(
        game_names(&cartes, &test_catalog(vec![])),
        ["Roblox", "Hades II", "MyRobloxGame"]
    );
}

#[test]
fn distingue_le_menu_des_cartes_et_garde_les_cartes_partiellement_visibles() {
    let catalogue = test_catalog(vec![json!({"name":"Roblox"})]);
    let page = [
        "Quêtes",
        "Roblox",
        "Disponible",
        "Nitro",
        "Messages privés",
        "Toutes les quêtes",
        "Joue à Path of Exile 2 pendant 15 minutes",
        "Quête acceptée",
    ];
    assert_eq!(
        game_names(quest_content(&page), &catalogue),
        ["Path of Exile 2"]
    );
    assert_eq!(
        game_names(quest_content(&page[6..]), &catalogue),
        ["Path of Exile 2"]
    );
    assert!(quest_content(&page[..5]).is_empty());
}

#[test]
fn distingue_les_jeux_des_recompenses_et_des_titres_de_campagne() {
    let cartes = [
        "QUÊTE : ARK: SURVIVAL ASCENDED",
        "Récupère a Noglin",
        "Joue à ARK: Survival Ascended pendant 15 minutes avec ton client Discord ouvert.",
        "Sélectionne une plateforme pour commencer",
        "QUÊTE : AUDIBLE'S EXOPLANET",
        "Récupère 700 Orbs",
        "Send transmissions across time and collect 700 orbs!",
        "Écouter maintenant",
        "Commencer la quête",
        "Récupère Avatar du Sauveur exclusif",
        "Joue à Path of Exile 2 pendant 15 minutes avec ton client Discord ouvert.",
        "Quête acceptée",
        "Promotion par ROBLOX",
        "QUÊTE : BUILD A BAKERY",
        "Joue à Build a Bakery on Roblox pendant 15 minutes avec ton client Discord ouvert.",
        "Jouer",
        "QUÊTE : GET MIMINO FOR FREE",
        "Récupère 700 Orbs",
        "Joue à Arknights: Endfield pendant 15 minutes pour gagner 700 Orbs.",
        "Quête acceptée",
        "Ordinateur",
    ];
    let catalogue = test_catalog(vec![
        json!({"name":"ARK: Survival Ascended"}),
        json!({"name":"Path of Exile 2"}),
        json!({"name":"Roblox"}),
        json!({"name":"Build a Bakery"}),
        json!({"name":"Audible's Exoplanet"}),
        json!({"name":"Arknights: Endfield"}),
    ]);
    assert_eq!(game_names(quest_content(&cartes), &catalogue), JEUX);
}

#[test]
fn reconstitue_les_liens_de_jeu_sans_catalogue() {
    // Windows peut isoler le texte du lien et regrouper la durée avec la récompense.
    let fragments = [
        "Joue à",
        "ARK: Survival Ascended",
        "pendant 15 minutes avec ton client Discord ouvert pour déverrouiller a Noglin.",
        "Récupère Avatar du Sauveur exclusif",
        "Joue à",
        "Path of Exile 2",
        "pendant 15 minutes avec ton client Discord ouvert",
        "Quête acceptée",
        "Joue à",
        "Build a Bakery on Roblox",
        "pendant",
        "15 minutes avec ton client Discord ouvert",
        "Jouer",
        "QUÊTE : GET MIMINO FOR FREE",
        "Récupère 700 Orbs",
        "Joue à",
        "Arknights: Endfield",
        "pendant 15 minutes pour gagner 700 Orbs.",
        "Quête acceptée",
        "Ordinateur",
    ];
    assert_eq!(
        game_names(quest_content(&fragments), &test_catalog(vec![])),
        JEUX
    );
}

#[test]
fn ne_confond_pas_une_consigne_generique_avec_un_nom_de_jeu() {
    let cartes = [
        "QUÊTE : OLD SCHOOL RUNESCAPE",
        "Récupère 700 Orbs",
        "Joue à l'un de ces jeux sélectionnés pendant 15 minutes avec ton client Discord ouvert.",
        "Joue à l’un des jeux suivants pendant 15 minutes.",
        "Play one of these selected games for 15 minutes.",
        "Play any of the following games for 15 minutes.",
    ];
    assert!(game_names(&cartes, &test_catalog(vec![])).is_empty());
    let catalogue = test_catalog(vec![json!({"name":"Old School RuneScape"})]);
    assert_eq!(game_names(&cartes, &catalogue), ["Old School RuneScape"]);
}

#[test]
fn ignore_une_carte_video_meme_si_le_jeu_est_dans_le_catalogue() {
    let cartes = [
        "QUÊTE : DISNEY DREAMLIGHT VALLEY",
        "Récupère 200 Orbs",
        "Déverrouille 1,2x",
        "Regarde la vidéo pour gagner 200 Orbs !",
        "QUÊTE : ARK: SURVIVAL ASCENDED",
        "Joue à ARK: Survival Ascended pendant 15 minutes.",
    ];
    let catalogue = test_catalog(vec![json!({"name":"Disney Dreamlight Valley"})]);
    assert_eq!(game_names(&cartes, &catalogue), ["ARK: Survival Ascended"]);
}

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

#[test]
fn stops_assembling_an_instruction_at_the_next_card() {
    let labels = [
        "Joue à",
        "QUÊTE : AUTRE CARTE",
        "15 minutes pour gagner 200 Orbs",
        "Watch the trailer for 15 minutes",
        "Play",
        "Hades II",
        "for 15 minutes to earn 200 Orbs",
    ];
    assert_eq!(game_names(&labels, &test_catalog(vec![])), ["Hades II"]);
}

#[test]
fn accepts_english_tabs_and_collapses_split_platform_names() {
    let lines = [
        "Play Red Herring for 30 minutes",
        "All Quests",
        "Play",
        "Build a Bakery",
        "on Roblox",
        "for 15 minutes",
        "Play Hades II for 20 min",
    ];
    let catalogue = test_catalog(vec![json!({"name":"Build a Bakery"})]);
    assert_eq!(
        game_names(quest_content(&lines), &catalogue),
        ["Roblox", "Hades II"]
    );
}

#[test]
fn generic_platform_and_audio_requests_are_ignored() {
    let lines = [
        "Jouer 15 minutes sur ordinateur",
        "Jouer pendant 15 minutes sur PC",
        "Listen now",
        "Roblox",
        "Available",
        "Play 15 minutes on PC",
    ];
    assert!(game_names(&lines, &library()).is_empty());
}
