//! Cargo exécute ce script avant de compiler Orbs. Il prépare les icônes Windows
//! et compile le programme de simulation que src/process.rs intègre à Orbs.exe.
//! L’utilisateur peut ainsi télécharger un seul fichier pour lancer l’application.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/simulation.rs");
    println!("cargo:rerun-if-changed=web/assets/orbs.ico");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let icons = icon_resources(include_bytes!("web/assets/orbs.ico"));
    let path = out.join("orbs.res");
    fs::write(&path, &icons).unwrap();
    println!("cargo:rustc-link-arg-bin=Orbs={}", path.display());

    // La simulation reprend l’icône d’Orbs et ajoute le modèle de sa petite fenêtre.
    let mut helper_resources = icons;
    resource(&mut helper_resources, 5, 1, &session_dialog());
    let helper_path = out.join("session.res");
    fs::write(&helper_path, helper_resources).unwrap();

    // On compile simulation.rs séparément pour la même architecture que l’application.
    // Cargo indique dans OUT_DIR où placer le programme obtenu.
    let mut compiler = Command::new(env::var_os("RUSTC").unwrap());
    compiler
        .args([
            "src/simulation.rs",
            "--edition=2024",
            "-C",
            "opt-level=s",
            "-C",
            "strip=symbols",
            "-C",
            "panic=abort",
            "-C",
            "target-feature=+crt-static",
            "--target",
        ])
        .arg(env::var_os("TARGET").unwrap())
        .arg(format!("-Clink-arg={}", helper_path.display()))
        .arg("-o")
        .arg(out.join("simulation.exe"));
    if let Ok(linker) = env::var("RUSTC_LINKER") {
        compiler.arg("-C").arg(format!("linker={linker}"));
    }
    assert!(
        compiler.status().unwrap().success(),
        "Failed to compile simulation.rs"
    );
}

/// Construit le modèle de fenêtre Win32 (DLGTEMPLATE). Les coordonnées sont
/// exprimées en unités de dialogue, dont la taille dépend de la police choisie.
fn session_dialog() -> Vec<u8> {
    const WS_CAPTION: u32 = 0x00c00000;
    const WS_SYSMENU: u32 = 0x00080000;
    const WS_MINIMIZEBOX: u32 = 0x00020000;
    const WS_EX_APPWINDOW: u32 = 0x00040000;
    const DS_CENTER: u32 = 0x0800;
    const DS_SETFONT: u32 = 0x0040;
    const STATIC: u16 = 0x82;
    const BUTTON: u16 = 0x80;
    const SS_ICON: u32 = 3;
    const SS_NOPREFIX: u32 = 0x80;
    const SS_ENDELLIPSIS: u32 = 0x4000;
    const DEFAULT_BUTTON: u32 = 0x10001; // WS_TABSTOP | BS_DEFPUSHBUTTON
    // Le dernier nombre de chaque ligne identifie un élément dans simulation.rs.
    // Dans l’ordre, on trouve l’icône, le nom du jeu, son état et le bouton d’arrêt.
    let controls = [
        (STATIC, SS_ICON, [12, 12, 24, 24], 100),
        (STATIC, SS_NOPREFIX | SS_ENDELLIPSIS, [40, 11, 140, 13], 101),
        (STATIC, SS_NOPREFIX, [40, 25, 140, 13], 102),
        (BUTTON, DEFAULT_BUTTON, [123, 46, 57, 16], 1),
    ];
    // WS_MINIMIZEBOX ajoute le bouton qui réduit la fenêtre sans arrêter la simulation.
    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | DS_CENTER | DS_SETFONT;
    let mut data = style.to_le_bytes().to_vec();
    data.extend(WS_EX_APPWINDOW.to_le_bytes());
    let header = [controls.len() as u16, 0, 0, 192, 72, 0, 0, 0, 9];
    data.extend(
        header
            .into_iter()
            .chain("Segoe UI\0".encode_utf16())
            .flat_map(u16::to_le_bytes),
    );
    for (class, flags, [x, y, w, h], id) in controls {
        data.resize(data.len().next_multiple_of(4), 0);
        data.extend((0x50000000 | flags).to_le_bytes()); // WS_CHILD | WS_VISIBLE
        data.extend(0_u32.to_le_bytes());
        data.extend(
            [x, y, w, h, id, 0xffff, class, 0, 0]
                .into_iter()
                .flat_map(u16::to_le_bytes),
        );
    }
    data
}

/// Ajoute directement une ressource au format Windows .res, avec son type,
/// son identifiant et son contenu. La compilation peut ainsi se passer de rc.exe.
fn resource(output: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    output.extend((data.len() as u32).to_le_bytes());
    output.extend(32_u32.to_le_bytes());
    for word in [0xffff, kind, 0xffff, id, 0, 0, 0, 0, 0, 0, 0, 0] {
        output.extend(word.to_le_bytes());
    }
    output.extend_from_slice(data);
    output.resize(output.len().next_multiple_of(4), 0);
}

/// Un fichier .ico peut contenir plusieurs tailles de la même image.
/// Chaque image devient une ressource et le groupe final permet à Windows
/// de choisir la plus adaptée à l’emplacement où il affiche l’icône.
fn icon_resources(ico: &[u8]) -> Vec<u8> {
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut records = Vec::new();
    resource(&mut records, 0, 0, &[]);
    let mut group = ico[..6].to_vec();
    for id in 1..=count {
        let start = 6 + 16 * usize::from(id - 1);
        let entry = &ico[start..start + 16];
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        resource(&mut records, 3, id, &ico[offset..offset + size]);
        group.extend_from_slice(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    resource(&mut records, 14, 1, &group);
    records
}
