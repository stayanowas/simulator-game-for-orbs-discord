use super::Ui;
use std::{cell::RefCell, ptr::null};
use tao::{event_loop::EventLoopProxy, platform::windows::WindowExtWindows, window::Window};
use windows_sys::{
    Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CALLBACK: u32 = WM_APP + 741;
thread_local! {
    static EVENTS:RefCell<Option<EventLoopProxy<Ui>>>=const {RefCell::new(None)};
}

// The subclass runs on Tao's thread. No borrowed pointers survive a callback.
unsafe extern "system" fn receive(
    hwnd: HWND,
    msg: u32,
    id: usize,
    data: isize,
    sub: usize,
    restart: usize,
) -> isize {
    let event = if msg == CALLBACK && id == 1 {
        match data as u32 {
            WM_LBUTTONUP => Some(Ui::Restore),
            WM_RBUTTONUP | WM_CONTEXTMENU => Some(Ui::TrayMenu),
            _ => None,
        }
    } else if msg as usize == restart && restart != 0 {
        Some(Ui::Restore)
    } else {
        unsafe {
            if msg == WM_NCDESTROY {
                RemoveWindowSubclass(hwnd, Some(receive), sub);
            }
            return DefSubclassProc(hwnd, msg, id, data);
        }
    };
    if let Some(event) = event {
        EVENTS.with(|slot| {
            if let Some(proxy) = slot.borrow().as_ref() {
                let _ = proxy.send_event(event);
            }
        });
    }
    0
}

pub struct Tray {
    icon: NOTIFYICONDATAW,
    active: bool,
    ready: bool,
}
impl Tray {
    pub fn new(window: &Window, proxy: EventLoopProxy<Ui>) -> Self {
        let hwnd = window.hwnd() as HWND;
        EVENTS.with(|slot| slot.replace(Some(proxy)));
        // Shared icon belongs to the window. Only the shell registration is ours.
        unsafe {
            let restart = RegisterWindowMessageW(w!("TaskbarCreated"));
            let mut icon = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: CALLBACK,
                hIcon: SendMessageW(hwnd, WM_GETICON, ICON_SMALL as usize, 0) as HICON,
                ..Default::default()
            };
            if icon.hIcon.is_null() {
                icon.hIcon = SendMessageW(hwnd, WM_GETICON, ICON_BIG as usize, 0) as HICON;
            }
            if icon.hIcon.is_null() {
                icon.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
            }
            icon.szTip[..4].copy_from_slice(&[79, 114, 98, 115]);
            let ready =
                restart != 0 && SetWindowSubclass(hwnd, Some(receive), 741, restart as usize) != 0;
            Self {
                icon,
                ready,
                active: false,
            }
        }
    }
    pub fn hide(&mut self, window: &Window) -> bool {
        if !self.active && self.ready {
            self.active = unsafe { Shell_NotifyIconW(NIM_ADD, &self.icon) != 0 };
        }
        if self.active {
            window.set_visible(false);
        }
        self.active
    }
    pub fn remove(&mut self) {
        if self.active {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &self.icon);
            }
            self.active = false;
        }
    }
    pub fn restore(&mut self, window: &Window) {
        if !self.active {
            return;
        }
        self.remove();
        window.set_visible(true);
        if window.is_minimized() {
            window.set_minimized(false);
        }
        unsafe {
            SetForegroundWindow(self.icon.hWnd);
        }
    }
    pub fn menu(&self, lang: &str) -> u32 {
        if !self.active {
            return 0;
        }
        let (open, quit) = match lang {
            "fr" => ("Ouvrir Orbs", "Quitter Orbs"),
            "de" => ("Orbs öffnen", "Orbs beenden"),
            "es" => ("Abrir Orbs", "Salir de Orbs"),
            "pt" => ("Abrir Orbs", "Sair do Orbs"),
            "tr" => ("Orbs’u aç", "Orbs’tan çık"),
            "it" => ("Apri Orbs", "Esci da Orbs"),
            "pl" => ("Otwórz Orbs", "Zakończ Orbs"),
            "nl" => ("Orbs openen", "Orbs afsluiten"),
            "id" => ("Buka Orbs", "Keluar dari Orbs"),
            _ => ("Open Orbs", "Quit Orbs"),
        };
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return 1;
            }
            for (id, text) in [(1, open), (2, quit)] {
                let label: Vec<_> = text.encode_utf16().chain([0]).collect();
                AppendMenuW(menu, MF_STRING, id, label.as_ptr());
            }
            let mut p = POINT::default();
            GetCursorPos(&mut p);
            SetForegroundWindow(self.icon.hWnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                p.x,
                p.y,
                0,
                self.icon.hWnd,
                null(),
            );
            PostMessageW(self.icon.hWnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            cmd as u32
        }
    }
}
