//! Adaptation des actions de la fenêtre à Windows.
use super::Ui;
use crate::protocol::failure;
use serde_json::{Value, json};
use std::{ffi::OsStr, os::windows::ffi::OsStrExt, ptr};
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoop,
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::{Icon, Window, WindowBuilder},
};
use windows_sys::Win32::UI::{
    Shell::ShellExecuteW,
    WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL},
};

fn fit(value: Option<f64>, normal: f64, minimum: f64, available: f64) -> f64 {
    value.unwrap_or(normal).max(minimum).min(available.max(1.0))
}

pub fn create(events: &EventLoop<Ui>, settings: &Value) -> Result<Window, tao::error::OsError> {
    let available = events
        .primary_monitor()
        .map(|display| display.size().to_logical::<f64>(display.scale_factor()))
        .unwrap_or(LogicalSize::new(1366.0, 900.0));
    let prefs = &settings["window"];
    let decorated = settings["ears"] == true && settings["eco"] != true;
    let room_width = if decorated {
        (available.width * 0.84)
            .max(960.)
            .min(available.width - 20.)
    } else {
        available.width - 20.
    };
    let width = fit(prefs["width"].as_f64(), 1280., 960., room_width);
    // Reserve room for the decoration and the taskbar in logical pixels.
    let margin = if settings["ears"] == true && settings["eco"] != true {
        (available.height * 0.125).min(width / 9.) + 52.
    } else {
        70.
    };
    let height = fit(
        prefs["height"].as_f64(),
        820.,
        600.,
        (available.height - margin)
            .max(600.)
            .min(available.height - 52.),
    );
    let icon = Icon::from_resource(1, None).ok();
    let room = if settings["ears"] == true && settings["eco"] != true {
        (available.height - height - 52.).clamp(0., width / 9.)
    } else {
        0.
    };
    WindowBuilder::new()
        .with_position(tao::dpi::LogicalPosition::new(
            (available.width - width) / 2.,
            room.max((available.height - height - 52.) / 2.),
        ))
        .with_title("Orbs")
        .with_visible(false)
        .with_window_icon(icon.clone())
        .with_taskbar_icon(icon)
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_inner_size(LogicalSize::new(width, height))
        .with_min_inner_size(LogicalSize::new(width.min(960.), height.min(600.)))
        .build(events)
}

pub fn action(window: &Window, cmd: &str) -> Value {
    match cmd {
        side if side.starts_with("size-") => {
            use tao::window::ResizeDirection::*;
            let edge = match &side[5..] {
                "n" => North,
                "ne" => NorthEast,
                "e" => East,
                "se" => SouthEast,
                "s" => South,
                "sw" => SouthWest,
                "w" => West,
                "nw" => NorthWest,
                _ => return failure("invalid_request"),
            };
            if !window.is_maximized() {
                let _ = window.drag_resize_window(edge);
            }
        }
        "drag" => {
            let _ = window.drag_window();
        }
        "maximize" => window.set_maximized(!window.is_maximized()),
        "minimize" => window.set_minimized(true),
        _ => return failure("invalid_request"),
    }
    json!({"ok":true,"maximized":window.is_maximized()})
}

pub fn launch_url(url: &str) -> Value {
    if let Some(id) = url
        .strip_prefix("https://steamdb.info/app/")
        .and_then(|s| s.strip_suffix("/config/"))
    {
        if id.parse::<u32>().is_ok() && id.bytes().all(|c| c.is_ascii_digit()) {
            return open(OsStr::new(url));
        }
    }
    match url {
        "https://discord.gg/FRFcvUtjAu"
        | "https://discord.com/developers/applications"
        | "https://support.discord.com/hc/fr/articles/217511547"
        | "https://polyformproject.org/licenses/noncommercial/1.0.0" => open(OsStr::new(url)),
        _ => failure("invalid_request"),
    }
}

pub fn open(target: &OsStr) -> Value {
    let native: Vec<_> = target.encode_wide().chain([0]).collect();
    // SAFETY: chemin du dossier local ou URL autorisée. La chaîne UTF-16
    // terminée par zéro reste valide jusqu'au retour de ShellExecuteW.
    let code = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            native.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    json!({"ok":code as isize>32})
}

pub fn startup_error(error: &str) {
    let title: Vec<_> = "Orbs\0".encode_utf16().collect();
    let message: Vec<_> = format!(
        "Impossible d’ouvrir Orbs.\n{error}\n\nVérifie WebView2 et l’accès au dossier de données.\0"
    )
    .encode_utf16()
    .collect();
    // SAFETY: la boîte modale se ferme avant la destruction des deux chaînes.
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prevents_offscreen_window() {
        assert_eq!(fit(Some(1600.), 1280., 960., 820.), 820.);
        assert_eq!(fit(None, 1280., 960., 2000.), 1280.);
        assert_eq!(fit(Some(-1.), 1280., 960., 2000.), 960.);
    }
    #[test]
    fn rejects_external_commands() {
        for link in [
            "file:///C:/test",
            "https://example.org/",
            "https://discord.com/developers/applications?extra",
        ] {
            assert_eq!(launch_url(link)["ok"], false);
        }
    }
}
