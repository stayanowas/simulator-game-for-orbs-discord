//! Fenêtre réduisible. Le programme possède une seule boîte de dialogue.
//! Aucun texte ni pointeur reçu par message Windows n'est interprété.
use crate::win32::*;
use std::{
    io::{self, Read},
    ptr,
    sync::OnceLock,
    thread,
};

struct Caption {
    name: String,
    english: bool,
}
static CAPTION: OnceLock<Caption> = OnceLock::new();
static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();

fn utf16(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

pub fn show(name: &str, english: bool, group: &str) {
    if CAPTION
        .set(Caption {
            name: name.to_owned(),
            english,
        })
        .is_err()
    {
        return;
    }
    let app_id = utf16(&format!("Orbs.Simulation.{group}"));
    // SAFETY: les ressources proviennent du module courant. La chaîne app_id
    // est terminée par zéro et vit au moins jusqu'au retour de l'appel.
    unsafe {
        SetProcessDPIAware();
        SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());
        DialogBoxParamW(GetModuleHandleW(ptr::null()), RESOURCE, 0, dispatch, 0);
    }
}

fn receive(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let len = u32::from_le_bytes(size) as usize;
    if !(33..=1_048_576).contains(&len) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut png = vec![0; len];
    input.read_exact(&mut png)?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(png)
}

fn watch(window: Handle) {
    let mut input = io::stdin().lock();
    if let Ok(png) = receive(&mut input) {
        let _ = IMAGE.set(png);
        // SAFETY: seuls des signaux sans données traversent la file Windows.
        unsafe {
            PostMessageW(window, IMAGE_READY, 0, 0);
        }
    }
    // Une icône absente ou invalide ne doit pas annuler le minuteur.
    let _ = io::copy(&mut input, &mut io::sink());
    unsafe {
        PostMessageW(window, WM_CLOSE, 0, 0);
    }
}

fn icon(png: &[u8], metric: i32) -> Handle {
    // Windows demande un tampon aligné sur 32 bits pour décoder l'image.
    let mut aligned = vec![0_u32; png.len().div_ceil(4)];
    let bytes = aligned.as_mut_ptr().cast::<u8>();
    // SAFETY: le vecteur contient au moins png.len() octets, les deux plages
    // sont distinctes et l'image reste valide pendant tout le décodage.
    unsafe {
        ptr::copy_nonoverlapping(png.as_ptr(), bytes, png.len());
        let side = GetSystemMetrics(metric);
        CreateIconFromResourceEx(bytes, png.len() as u32, 1, 0x0003_0000, side, side, 0)
    }
}

fn display_icon(window: Handle, big: Handle, small: Handle) {
    if big == 0 {
        return;
    }
    let small = if small == 0 { big } else { small };
    // SAFETY: les icônes restent vivantes pendant toute la durée de la fenêtre.
    unsafe {
        SendMessageW(window, WM_SETICON, 1, big);
        SendMessageW(window, WM_SETICON, 0, small);
        SendDlgItemMessageW(window, 100, STM_SETICON, big as usize, 0);
    }
}

fn init(window: Handle) {
    let Some(caption) = CAPTION.get() else { return };
    let (label, stop) = if caption.english {
        ("Simulation running", "Stop")
    } else {
        ("Simulation en cours", "Arrêter")
    };
    // SAFETY: les libellés UTF-16 sont copiés lors de ces appels synchrones.
    let fallback = unsafe {
        SetWindowTextW(window, utf16(&format!("{} — Orbs", caption.name)).as_ptr());
        for (id, text) in [(1, stop), (101, caption.name.as_str()), (102, label)] {
            SetDlgItemTextW(window, id, utf16(text).as_ptr());
        }
        LoadIconW(GetModuleHandleW(ptr::null()), RESOURCE)
    };
    display_icon(window, fallback, fallback);
    if thread::Builder::new().spawn(move || watch(window)).is_err() {
        unsafe {
            EndDialog(window, 1);
        }
    }
}

unsafe extern "system" fn dispatch(window: Handle, msg: u32, w: usize, _l: isize) -> isize {
    match msg {
        WM_INITDIALOG => init(window),
        IMAGE_READY => {
            if let Some(png) = IMAGE.get() {
                display_icon(window, icon(png, 11), icon(png, 49));
            }
        }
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
