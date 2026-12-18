//! Small, inert session window compiled into Orbs by build.rs.
#![windows_subsystem = "windows"]
use std::{io::Read, process, ptr, thread, time::Duration};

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

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn set_icons(window: Handle, large: Handle, small: Handle) {
    // All icons remain live for the lifetime of this single-window process.
    unsafe {
        SendMessageW(window, WM_SETICON, ICON_BIG, large);
        SendMessageW(window, WM_SETICON, ICON_SMALL, small);
        SendDlgItemMessageW(window, 100, STM_SETICON, large as usize, 0);
    }
}

fn receive_icon(window: Handle, pipe: &mut impl Read) -> std::io::Result<()> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length)?;
    let size = u32::from_le_bytes(length);
    if !(33..=1_048_576).contains(&size) {
        return Ok(());
    }
    // Win32 requires DWORD-aligned RT_ICON data. The parent sends a single PNG.
    let mut words = vec![0u32; (size as usize).div_ceil(4)];
    let bytes =
        unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), size as usize) };
    pipe.read_exact(bytes)?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(());
    }
    // Decode at both native icon sizes so the title and taskbar stay crisp.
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

unsafe extern "system" fn dialog(window: Handle, message: u32, w: usize, l: isize) -> isize {
    match message {
        WM_INITDIALOG => {
            // DialogBoxParamW is synchronous. The session lives until it returns.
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
            thread::spawn(move || {
                let mut pipe = std::io::stdin().lock();
                let _ = receive_icon(window, &mut pipe);
                // The pipe closes on Stop, on timeout or if the parent exits.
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
    let Some(minutes) = args
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v <= 1440)
    else {
        return;
    };
    if minutes > 0 {
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(minutes * 60));
            process::exit(0);
        });
    }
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
    // A distinct taskbar group for each game, even when two games use the same executable name.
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
