//! Contrôles sur les ressources finales réellement incorporées à Orbs.exe.
//! Ne pas relire les fragments séparément, deux vues peuvent par exemple
//! utiliser le même identifiant sans qu’aucune des deux ne soit invalide seule.
use regex::Regex;
use std::collections::HashSet;

const PAGE: &str = include_str!(concat!(env!("OUT_DIR"), "/index.html"));
const CSS: &str = include_str!(concat!(env!("OUT_DIR"), "/orbs.css"));
const SCRIPTS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/scripts.rs"));

fn captures<'a>(content: &'a str, pattern: &str) -> Vec<&'a str> {
    Regex::new(pattern)
        .unwrap()
        .captures_iter(content)
        .map(|hit| hit.get(1).unwrap().as_str())
        .collect()
}

fn attributes(key: &str) -> Vec<&'static str> {
    captures(PAGE, &format!(r#"\s{key}\s*=\s*["']([^"']+)["']"#))
}

#[test]
fn assembled_labels_and_controls_have_unique_targets() {
    let mut ids = HashSet::new();
    for id in attributes("id") {
        assert!(ids.insert(id), "Identifiant dupliqué {id}");
    }
    for key in [
        "for",
        "aria-labelledby",
        "aria-describedby",
        "aria-controls",
    ] {
        for id in attributes(key).into_iter().flat_map(str::split_whitespace) {
            assert!(
                ids.contains(id),
                "Référence {key} vers un élément absent {id}"
            );
        }
    }
}

#[test]
fn navigation_reaches_each_view_and_its_styles() {
    let views = attributes("data-view");
    let links = attributes("data-nav");
    assert!(views.contains(&"home") && views.contains(&"library"));
    assert_eq!(views.len(), views.iter().collect::<HashSet<_>>().len());
    for view in &views {
        assert!(links.contains(view), "Vue inaccessible {view}");
    }
    for target in links {
        // Le raccourci Favoris sélectionne un onglet de la bibliothèque.
        let view = if target == "favorites" {
            "library"
        } else {
            target
        };
        assert!(views.contains(&view), "Destination absente {view}");
    }
    assert!(attributes("href").contains(&"/css/style.css"));
    assert!(CSS.contains(".view.active") && CSS.contains(".hidden"));
    assert!(
        !CSS.contains("@import"),
        "Les styles doivent être embarqués"
    );
}

#[test]
fn svg_symbols_exist_for_html_and_script_icons() {
    let symbols = captures(PAGE, r#"<symbol\b[^>]*\sid=["']([^"']+)["']"#);
    assert!(!symbols.is_empty());
    for reference in captures(PAGE, r#"<use\b[^>]*\shref=["']([^"']+)["']"#) {
        let local = reference.strip_prefix('#').expect("Symbole SVG externe");
        assert!(symbols.contains(&local), "Symbole SVG inconnu {local}");
    }
    for &(path, bytes) in SCRIPTS {
        let js = std::str::from_utf8(bytes).unwrap();
        for name in captures(js, r#"\bicon\(\s*["']([\w-]+)["']"#) {
            let id = format!("i-{name}");
            assert!(
                symbols.contains(&id.as_str()),
                "Icône {id} absente pour {path}"
            );
        }
    }
}

#[test]
fn entrypoints_and_module_imports_resolve_locally() {
    let files: HashSet<_> = SCRIPTS.iter().map(|(path, _)| *path).collect();
    let entries = captures(PAGE, r#"<script\b[^>]*\ssrc=["']([^"']+)["']"#);
    assert!(!entries.is_empty());
    for entry in entries {
        assert!(files.contains(entry), "Module initial manquant {entry}");
    }
    for src in attributes("src") {
        assert!(
            files.contains(src) || src.strip_prefix('/').unwrap_or(src) == "assets/orbs-logo.png",
            "Source inaccessible {src}"
        );
    }
    for &(path, bytes) in SCRIPTS {
        let js = std::str::from_utf8(bytes).unwrap();
        // Imports statiques, réexportations et imports dynamiques littéraux.
        let imports = captures(js, r#"\b(?:from\s+|import\s*(?:\(\s*)?)["']([^"']+)["']"#);
        for import in imports {
            let target = match import.strip_prefix("./") {
                Some(file) => format!("/js/{file}"),
                None => import.to_owned(),
            };
            assert!(
                files.contains(target.as_str()),
                "Module absent ou externe {import} dans {path}"
            );
        }
    }
}
