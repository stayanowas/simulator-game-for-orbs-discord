//! L'interface est assemblée à la compilation. WebView2 reçoit le HTML complet
//! dès la première requête, puis demande les modules JavaScript à la même origine.
use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{} — {e}", path.display()))
}

fn page() -> String {
    let mut html = text(Path::new("web/index.html"));
    for file in files("web/views", "html") {
        let marker = format!("{{{{{}}}}}", file.file_stem().unwrap().to_str().unwrap());
        assert_eq!(html.matches(&marker).count(), 1, "Vérifier {marker}");
        html = html.replace(&marker, text(&file).trim());
    }
    html = html.replace("{{version}}", env!("CARGO_PKG_VERSION"));
    assert!(!html.contains("{{"), "Fragment HTML manquant");
    html
}

fn files(dir: &str, extension: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|ext| ext == extension) && !p.is_symlink() && p.is_file()
        })
        .collect();
    paths.sort();
    paths
}

pub fn assemble(out: &Path) {
    fs::write(out.join("index.html"), page()).unwrap();
    let mut scripts = String::from("&[\n");
    for path in files("web/js", "js") {
        let file = path.file_name().unwrap().to_str().unwrap();
        assert!(
            file.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        );
        writeln!(scripts,r#"("/js/{file}", include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"),"/web/js/{file}"))),"#).unwrap();
    }
    scripts.push_str("]\n");
    fs::write(out.join("scripts.rs"), scripts).unwrap();
    let mut css = String::new();
    for file in files("web/css", "css") {
        css.push_str(&text(&file));
        css.push('\n');
    }
    fs::write(out.join("orbs.css"), css).unwrap();
}
