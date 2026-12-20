//! Prépare les ressources hors ligne. Le dossier de sortie appartient à Cargo.
//! Aucune donnée du profil de l'utilisateur ne participe à la compilation.
#[path = "build/resources.rs"]
mod resources;
#[path = "build/site.rs"]
mod site;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn build_session(out: &Path, resource: &Path) {
    let mut rustc = Command::new(env::var_os("RUSTC").expect("RUSTC"));
    rustc
        .args([
            "session/main.rs",
            "--crate-name",
            "orbs_session",
            "--edition=2024",
            "-Copt-level=s",
            "-Cstrip=symbols",
            "-Cpanic=abort",
            "-Ctarget-feature=+crt-static",
            "--target",
        ])
        .arg(env::var_os("TARGET").unwrap())
        .arg(format!("-Clink-arg={}", resource.display()))
        .arg("-o")
        .arg(out.join("session.exe"));
    if let Some(linker) = env::var_os("RUSTC_LINKER") {
        rustc.arg(format!("-Clinker={}", linker.to_string_lossy()));
    }
    let status = rustc.status().expect("Lancement du compilateur Rust");
    assert!(
        status.success(),
        "La compilation de la fenêtre de session a échoué"
    );
}

fn main() {
    for entry in ["build.rs", "build", "web", "session", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={entry}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    site::assemble(&out);
    let mut assets = resources::Bundle::from_ico(include_bytes!("web/assets/orbs.ico"));
    let app = out.join("orbs.res");
    fs::write(&app, assets.bytes()).expect("Icône Orbs");
    println!("cargo:rustc-link-arg-bin=Orbs={}", app.display());

    assets.add_dialog();
    let dialog = out.join("session.res");
    fs::write(&dialog, assets.bytes()).expect("Ressources de la session");
    build_session(&out, &dialog);
}
