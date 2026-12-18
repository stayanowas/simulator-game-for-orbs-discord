//! Programme de session compilé par build.rs et lancé par src/process.rs.
//! Il affiche la petite fenêtre si on le lui demande et attend le signal
//! de fermeture d’Orbs. Il peut aussi fonctionner sans fenêtre.
#![windows_subsystem = "windows"]
use std::{io::Read, process, ptr, thread};

type Handle = isize;
type DialogProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
const WM_INITDIALOG: u32 = 0x0110;
const WM_COMMAND: u32 = 0x0111;
const WM_CLOSE: u32 = 0x0010;
const WM_SETICON: u32 = 0x0080;
const STM_SETICON: u32 = 0x0170;
const WM_GAME_ICON: u32 = 0x8001; // WM_APP + 1
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;
const RESOURCE: *const u16 = 1 as *const u16; // MAKEINTRESOURCEW(1)

// Ces déclarations permettent d’appeler directement les fonctions de Windows
// pour créer la fenêtre et associer au jeu son icône dans la barre des tâches.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDPIAware() -> i32;
    fn DialogBoxParamW(
        module: Handle,
        name: *const u16,
        owner: Handle,
        proc: DialogProc,
        param: isize,
    ) -> isize;
    fn EndDialog(window: Handle, result: isize) -> i32;
    fn SetWindowTextW(window: Handle, title: *const u16) -> i32;
    fn SetDlgItemTextW(window: Handle, control: i32, text: *const u16) -> i32;
    fn LoadIconW(module: Handle, name: *const u16) -> Handle;
    fn CreateIconFromResourceEx(
        bytes: *mut u8,
        size: u32,
        icon: i32,
        version: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Handle;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SendMessageW(window: Handle, msg: u32, w: usize, l: isize) -> isize;
    fn SendDlgItemMessageW(window: Handle, id: i32, msg: u32, w: usize, l: isize) -> isize;
    fn PostMessageW(window: Handle, msg: u32, w: usize, l: isize) -> i32;
}

/// Les fonctions Windows dont le nom finit par W attendent du texte UTF-16 terminé par un zéro.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn set_icons(window: Handle, large: Handle, small: Handle) {
    // L’icône apparaît dans le titre, la barre des tâches et le contenu de la fenêtre.
    // Windows peut continuer à utiliser les deux tailles pendant toute la session.
    unsafe {
        SendMessageW(window, WM_SETICON, ICON_BIG, large);
        SendMessageW(window, WM_SETICON, ICON_SMALL, small);
        SendDlgItemMessageW(window, 100, STM_SETICON, large as usize, 0);
    }
}

/// Lit la taille puis l’image envoyées par send_icon dans process.rs.
/// Si l’image manque ou ne peut pas être décodée, le logo Orbs reste en place.
fn receive_icon(window: Handle, pipe: &mut impl Read) -> std::io::Result<()> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length)?;
    let size = u32::from_le_bytes(length);
    if !(33..=1_048_576).contains(&size) {
        return Ok(());
    }
    // Un tableau de u32 garantit l’alignement sur quatre octets exigé par Windows.
    // On réserve un mot de plus si les derniers octets du PNG forment un groupe incomplet.
    let mut words = vec![0u32; (size as usize).div_ceil(4)];
    let bytes =
        unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), size as usize) };
    pipe.read_exact(bytes)?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(());
    }
    // Windows indique deux tailles adaptées à l’écran, une pour la grande icône
    // et une pour la petite. On décode le PNG aux deux dimensions.
    unsafe {
        let large_size = GetSystemMetrics(11); // SM_CXICON
        let small_size = GetSystemMetrics(49); // SM_CXSMICON
        let large = CreateIconFromResourceEx(
            bytes.as_mut_ptr(),
            size,
            1,
            0x00030000,
            large_size,
            large_size,
            0,
        );
        if large != 0 {
            let small = CreateIconFromResourceEx(
                bytes.as_mut_ptr(),
                size,
                1,
                0x00030000,
                small_size,
                small_size,
                0,
            );
            // La fenêtre appliquera les icônes dans son propre fil d’exécution.
            PostMessageW(
                window,
                WM_GAME_ICON,
                large as usize,
                if small == 0 { large } else { small },
            );
        }
    }
    Ok(())
}

struct Session {
    name: String,
    english: bool,
}

// Windows appelle cette fonction à l’ouverture, à la réception de l’icône
// et quand l’utilisateur clique sur « Arrêter » ou sur la croix.
unsafe extern "system" fn dialog(window: Handle, message: u32, w: usize, l: isize) -> isize {
    match message {
        WM_INITDIALOG => {
            // DialogBoxParamW bloque la fonction main jusqu’à la fermeture de la fenêtre.
            // Le pointeur vers la session reste donc valide pendant cet appel.
            let session = unsafe { &*(l as *const Session) };
            let (status, stop) = if session.english {
                ("Simulation running", "Stop")
            } else {
                ("Simulation en cours", "Arrêter")
            };
            let title = format!("{} — Orbs", session.name);
            unsafe {
                SetWindowTextW(window, wide(&title).as_ptr());
                SetDlgItemTextW(window, 101, wide(&session.name).as_ptr());
                SetDlgItemTextW(window, 102, wide(status).as_ptr());
                SetDlgItemTextW(window, 1, wide(stop).as_ptr());
                let fallback = LoadIconW(GetModuleHandleW(ptr::null()), RESOURCE);
                set_icons(window, fallback, fallback);
            }
            // La réception peut attendre jusqu’à la fin de la session si le jeu
            // n’a pas d’icône. La fenêtre doit rester utilisable pendant ce temps.
            thread::spawn(move || {
                let mut pipe = std::io::stdin().lock();
                let _ = receive_icon(window, &mut pipe);
                // Le canal se ferme sur demande d’arrêt, à l’échéance du minuteur
                // ou à la fermeture de l’application principale.
                let _ = pipe.read(&mut [0]);
                process::exit(0);
            });
        }
        WM_GAME_ICON => set_icons(window, w as Handle, l),
        WM_CLOSE => unsafe {
            EndDialog(window, 0);
        },
        WM_COMMAND if matches!(w & 0xffff, 1 | 2) => unsafe {
            EndDialog(window, 0);
        },
        _ => return 0,
    }
    1
}

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--orbs-session") {
        return;
    }
    // Pour une session sans fenêtre, Orbs omet le nom et n’envoie aucune icône.
    // La lecture attend alors simplement que le canal se ferme.
    let Some(name) = args.next() else {
        let _ = std::io::stdin().read(&mut [0]);
        return;
    };
    let session = Session {
        name,
        english: args.next().as_deref() == Some("en"),
    };
    let app_id = wide(&format!(
        "Orbs.Simulation.{}",
        args.next().unwrap_or_default()
    ));
    // Dans la barre des tâches, Windows peut distinguer deux jeux dont les
    // exécutables portent le même nom grâce à cet identifiant propre au jeu.
    unsafe {
        SetProcessDPIAware();
        SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());
        let module = GetModuleHandleW(ptr::null());
        DialogBoxParamW(
            module,
            RESOURCE,
            0,
            dialog,
            ptr::from_ref(&session) as isize,
        );
    }
}
