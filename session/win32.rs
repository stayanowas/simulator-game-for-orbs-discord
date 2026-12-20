//! Sous-ensemble de Win32 utilisé par le programme de session autonome.
//! Les ressources qui portent le numéro 1 sont créées par build/resources.rs.
pub type Handle = isize;
type Callback = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
pub const RESOURCE: *const u16 = 1 as *const u16;
pub const WM_CLOSE: u32 = 0x10;
pub const WM_SETICON: u32 = 0x80;
pub const WM_INITDIALOG: u32 = 0x110;
pub const WM_COMMAND: u32 = 0x111;
pub const STM_SETICON: u32 = 0x170;
pub const IMAGE_READY: u32 = 0x8001; // WM_APP + 1

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetModuleHandleW(module: *const u16) -> Handle;
}
#[link(name = "shell32")]
unsafe extern "system" {
    pub fn SetCurrentProcessExplicitAppUserModelID(name: *const u16) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    pub fn SetProcessDPIAware() -> i32;
    pub fn DialogBoxParamW(
        h: Handle,
        template: *const u16,
        parent: Handle,
        callback: Callback,
        init: isize,
    ) -> isize;
    pub fn EndDialog(h: Handle, result: isize) -> i32;
    pub fn SetWindowTextW(h: Handle, text: *const u16) -> i32;
    pub fn SetDlgItemTextW(h: Handle, id: i32, text: *const u16) -> i32;
    pub fn LoadIconW(module: Handle, id: *const u16) -> Handle;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn CreateIconFromResourceEx(
        raw: *mut u8,
        len: u32,
        icon: i32,
        version: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Handle;
    pub fn SendMessageW(h: Handle, msg: u32, w: usize, l: isize) -> isize;
    pub fn SendDlgItemMessageW(h: Handle, id: i32, msg: u32, w: usize, l: isize) -> isize;
    pub fn PostMessageW(h: Handle, msg: u32, w: usize, l: isize) -> i32;
}
