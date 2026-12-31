//! Two owned, click-through surfaces. No extra WebView, assets or worker threads.
use serde_json::Value;
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use tao::{platform::windows::WindowExtWindows, window::Window};
use windows_sys::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
    core::w,
};

#[derive(Default)]
pub struct Decoration {
    panes: Vec<HWND>,
    palette: Option<[u32; 2]>,
    moving: bool,
    frame: usize,
    wake: Option<Instant>,
    painted: Option<(i32, usize)>,
}

// Scanlines use a rounded tip and a wide base. The tip swings outward as it folds.
fn raster(size: SIZE, color: u32, mirror: bool, phase: usize) -> Vec<u8> {
    let bend = [0., 0.17, 0.64, 1., 0.55, 0.12, 0., 0., 0., 0., 0., 0.][phase];
    let mut bytes = Vec::with_capacity((size.cx * size.cy * 4) as usize);
    let [_, red, green, blue] = color.to_be_bytes();
    for y in 0..size.cy {
        let v = y as f32 / size.cy as f32;
        let t = (v - 0.155 - bend * 0.34) / (0.845 - bend * 0.34);
        let mid = 0.5 - (1. - t) * (0.105 + bend * 0.15);
        let radius = 0.34 * t.max(0.).sqrt() * (0.78 + 0.22 * t);
        for x in 0..size.cx {
            let u = if mirror { size.cx - 1 - x } else { x } as f32 / size.cx as f32;
            let d = (radius - (u - mid).abs()) * 1.6 + t.min(0.);
            let (alpha, brightness, white) = if d > 0.106 && t > 0.18 {
                (1., 1., 0.43 + 0.20 * t)
            } else if d > 0.018 {
                (1., 0.22 + 0.33 * (1. - d / 0.106), 0.03)
            } else if d >= -0.008 {
                (1., 1., 0.63)
            } else {
                ((1. + (d + 0.008) * 7.).max(0.).powi(3) * 0.82, 1., 0.)
            };
            for channel in [blue, green, red] {
                bytes.push(
                    ((channel as f32 * brightness * (1. - white) + 255. * white) * alpha) as u8,
                );
            }
            bytes.push((255. * alpha) as u8);
        }
    }
    bytes
}

impl Decoration {
    pub fn configure(&mut self, data: &Value, window: &Window) {
        let parse = |i: usize| {
            data[i]
                .as_str()
                .and_then(|v| v.strip_prefix('#'))
                .filter(|v| v.len() == 6)
                .and_then(|s| u32::from_str_radix(s, 16).ok())
        };
        self.palette = parse(0).zip(parse(1)).map(|(a, b)| [a, b]);
        self.moving = data[2].as_bool() == Some(true);
        self.frame = 0;
        self.painted = None;
        self.refresh(window);
    }

    pub fn next(&self) -> Option<Instant> {
        self.wake
    }
    pub fn tick(&mut self, window: &Window) {
        if self.wake.is_some_and(|at| Instant::now() >= at) {
            self.frame = (self.frame + 1) % 12;
            self.refresh(window);
        }
    }
    fn clear(&mut self) {
        self.wake = None;
        self.painted = None;
        for pane in self.panes.drain(..) {
            // SAFETY: created by this UI thread, never shared.
            unsafe {
                DestroyWindow(pane);
            }
        }
    }
    pub fn refresh(&mut self, window: &Window) {
        let Some(colors) = self.palette else {
            return self.clear();
        };
        let parent = window.hwnd() as HWND;
        let mut r = RECT::default();
        // SAFETY: valid owner and stack rectangle; all work stays on the Tao thread.
        if unsafe {
            IsZoomed(parent) != 0 || IsIconic(parent) != 0 || GetWindowRect(parent, &mut r) == 0
        } {
            return self.clear();
        }
        let top = window.current_monitor().map_or(0, |m| m.position().y);
        let width = r.right - r.left;
        let h = (r.top - top).min(width / 9).min(190);
        if h < 12 {
            return self.clear();
        }
        let size = SIZE {
            cx: h * 8 / 5,
            cy: h,
        };
        let pose = if self.frame > 5 { 0 } else { self.frame };
        for i in 0..2 {
            let pos = POINT {
                x: r.left + width * [30, 70][i] / 100 - size.cx / 2,
                y: r.top - h,
            };
            // SAFETY: the popup owns no pointers. Pixels stay alive until CreateBitmap
            // copies them; restore the selected object before releasing the GDI handles.
            unsafe {
                if self.panes.len() <= i {
                    let pane = CreateWindowExW(
                        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                        w!("STATIC"),
                        w!(""),
                        WS_POPUP,
                        0,
                        0,
                        1,
                        1,
                        parent,
                        null_mut(),
                        null_mut(),
                        null_mut(),
                    );
                    if pane.is_null() {
                        return self.clear();
                    }
                    self.panes.push(pane);
                }
                let pane = self.panes[i];
                if self.painted != Some((h, pose)) {
                    let buffer = raster(size, colors[i], i == 1, pose);
                    let bmp = CreateBitmap(size.cx, size.cy, 1, 32, buffer.as_ptr().cast());
                    let dc = CreateCompatibleDC(null_mut());
                    if !bmp.is_null() && !dc.is_null() {
                        let previous = SelectObject(dc, bmp);
                        let mix = BLENDFUNCTION {
                            BlendOp: 0,
                            BlendFlags: 0,
                            SourceConstantAlpha: 255,
                            AlphaFormat: 1,
                        };
                        UpdateLayeredWindow(
                            pane,
                            null_mut(),
                            &pos,
                            &size,
                            dc,
                            &POINT::default(),
                            0,
                            &mix,
                            ULW_ALPHA,
                        );
                        SelectObject(dc, previous);
                    }
                    if !bmp.is_null() {
                        DeleteObject(bmp);
                    }
                    if !dc.is_null() {
                        DeleteDC(dc);
                    }
                    ShowWindow(pane, SW_SHOWNOACTIVATE);
                } else {
                    SetWindowPos(
                        pane,
                        null_mut(),
                        pos.x,
                        pos.y,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                }
            }
        }
        self.painted = Some((h, pose));
        self.wake = self
            .moving
            .then(|| Instant::now() + Duration::from_millis(135));
    }
}
impl Drop for Decoration {
    fn drop(&mut self) {
        self.clear();
    }
}
