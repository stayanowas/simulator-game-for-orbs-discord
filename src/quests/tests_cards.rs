use super::{game_names, quest_content};
use crate::catalog::test_catalog;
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
