//! Small, inert session window compiled into Orbs by build.rs.
#![windows_subsystem = "windows"]
use std::{io::Read, process, ptr, thread, time::Duration};

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(
        owner: *mut std::ffi::c_void,
        text: *const u16,
        title: *const u16,
        style: u32,
    ) -> i32;
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some("--orbs-session") = args.next().as_deref() else {
        return;
    };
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
    if let Some(name) = args.next() {
        thread::spawn(move || {
            let title: Vec<_> = "Orbs — Simulation\0".encode_utf16().collect();
            let text: Vec<_> = format!("{name}\n\nOK · Arrêter / Stop\0")
                .encode_utf16()
                .collect();
            // The strings are nul-terminated and live for the full modal call.
            unsafe {
                MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x40);
            }
            process::exit(0);
        });
    }
    // Orbs holds the write end of the pipe. Closing it also handles parent crashes.
    let _ = std::io::stdin().read(&mut [0]);
}
