//! Petit programme indépendant, sans WebView et sans accès à Discord.
//! La fermeture du canal d'entrée signale la fin de la session, y compris
//! quand l'application principale a quitté de manière inattendue.
#![windows_subsystem = "windows"]
mod dialog;
mod win32;

use std::io::{self, Read};

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--orbs-session") {
        return;
    }
    match (args.next(), args.next(), args.next()) {
        (Some(name), Some(lang), Some(group)) => dialog::show(&name, lang == "en", &group),
        (None, None, None) => {
            let _ = io::stdin().read(&mut [0]);
        }
        _ => {}
    }
}
