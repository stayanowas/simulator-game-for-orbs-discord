//! Four owned, click-through surfaces. No extra WebView, assets or worker threads.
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
    painted: [Option<(i32, usize)>; 4],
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
            let (alpha, brightness, white) = if d > 0.064 {
                (1., 1., 0.43 + 0.20 * t)
            } else if d > 0.018 {
                (1., 0.24 + 0.26 * (1. - d / 0.064), 0.03)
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

// Three curved, tapered strokes. Each tip has a slightly different phase.
fn whiskers(size: SIZE, color: u32, right: bool, frame: usize) -> Vec<u8> {
    let [_, r, g, b] = color.to_be_bytes();
    let mut pixels = vec![0; (size.cx * size.cy * 4) as usize];
    let time = std::f32::consts::TAU * frame as f32 / 48.;
    let scale = size.cy as f32;
    for x in 0..size.cx {
        let u = (x as f32 + 0.5) / size.cx as f32;
        let column = if right { x } else { size.cx - 1 - x };
        for n in -1..=1 {
            let strand = n as f32;
            let f = u / (0.945 - strand.abs() * 0.075);
            if f >= 1. {
                continue;
            }
            let swing = (time + strand * 0.52 + f * 0.75).sin();
            let center = scale
                * (0.5 + strand * (0.10 + 0.22 * f) + 0.085 * f * swing - 0.045 * f * (1. - f));
            let radius = (scale * 0.016).clamp(1.3, 3.2) * (1. - 0.74 * f);
            let fade = ((1. - f) * 13.).min(1.);
            for y in ((center - 13.) as i32).max(0)..((center + 14.) as i32).min(size.cy) {
                let d = ((y as f32 + 0.5 - center).abs() - radius).max(0.);
                let core = (1. - d).max(0.);
                let alpha = fade * (core + (1. - core) * 0.58 * (-0.36 * d).exp());
                let index = ((y * size.cx + column) * 4) as usize;
                if alpha * 255. <= pixels[index + 3] as f32 {
                    continue;
                }
                for (i, c) in [b, g, r].into_iter().enumerate() {
                    pixels[index + i] =
                        ((c as f32 + (255. - c as f32) * 0.65 * core) * alpha) as u8;
                }
                pixels[index + 3] = (alpha * 255.) as u8;
            }
        }
    }
    pixels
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
        self.painted = [None; 4];
        self.refresh(window);
    }

    pub fn next(&self) -> Option<Instant> {
        self.wake
    }
    pub fn tick(&mut self, window: &Window) {
        if self.wake.is_some_and(|at| Instant::now() >= at) {
            self.frame = (self.frame + 1) % 48;
            self.refresh(window);
        }
    }
    fn clear(&mut self) {
        self.wake = None;
        self.painted = [None; 4];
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
            IsWindowVisible(parent) == 0 || IsZoomed(parent) != 0 || IsIconic(parent) != 0 || GetWindowRect(parent, &mut r) == 0
        } {
            return self.clear();
        }
        let top = window.current_monitor().map_or(0, |m| m.position().y);
        let width = r.right - r.left;
        let h = (r.top - top).min(width / 9).min(190);
        let length = (width / 11).clamp(55, 170);
        let step = self.frame / 4;
        for i in 0..4 {
            let side = i % 2;
            let cheek = i >= 2;
            let pose = if cheek {
                self.frame
            } else if step < 6 {
                step
            } else {
                0
            };
            let dim = if cheek { length } else { h.max(1) };
            let size = SIZE {
                cx: if cheek { dim } else { dim * 8 / 5 },
                cy: dim,
            };
            let pos = if cheek {
                POINT {
                    x: if side == 0 { r.left - length } else { r.right },
                    y: r.top + (r.bottom - r.top) * 46 / 100 - length / 2,
                }
            } else {
                POINT {
                    x: r.left + width * [30, 70][side] / 100 - size.cx / 2,
                    y: r.top - dim,
                }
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
                if !cheek && h < 12 {
                    ShowWindow(pane, SW_HIDE);
                    self.painted[i] = None;
                    continue;
                }
                if self.painted[i] != Some((dim, pose)) {
                    let buffer = if cheek {
                        whiskers(size, colors[side], side == 1, pose)
                    } else {
                        raster(size, colors[side], side == 1, pose)
                    };
                    self.painted[i] = Some((dim, pose));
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
                    if IsWindowVisible(pane) == 0 {
                        ShowWindow(pane, SW_SHOWNOACTIVATE);
                    }
                } else if self.wake.is_none_or(|at| Instant::now() < at) {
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
        self.wake = self
            .moving
            .then(|| Instant::now() + Duration::from_millis(36));
    }
}
impl Drop for Decoration {
    fn drop(&mut self) {
        self.clear();
    }
}

#[test]
fn inner_tip_is_lit_in_every_pose() {
    for frame in 0..6 {
        let size = SIZE { cx: 160, cy: 100 };
        let pixels = raster(size, 0xff0000, false, frame);
        let row = (0..100)
            .find(|y| {
                pixels[y * 640..(y + 1) * 640]
                    .chunks_exact(4)
                    .any(|p| p[3] == 255)
            })
            .unwrap();
        assert!(
            pixels[(row + 4) * 640..(row + 5) * 640]
                .chunks_exact(4)
                .any(|p| p[1] > 90 && p[3] == 255)
        );
    }
}

#[test]
fn whiskers_are_mirrored_and_animated() {
    let s = SIZE { cx: 112, cy: 112 };
    let a = whiskers(s, 0xff2277, false, 0);
    let b = whiskers(s, 0xff2277, true, 0);
    assert_ne!(b, whiskers(s, 0xff2277, true, 18));
    for (l, r) in a.chunks_exact(448).zip(b.chunks_exact(448)) {
        assert!(l.chunks_exact(4).eq(r.chunks_exact(4).rev()));
    }
}
