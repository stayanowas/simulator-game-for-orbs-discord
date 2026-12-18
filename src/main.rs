#![windows_subsystem = "windows"]
mod bridge;
mod catalog;
mod process;
mod quests;
mod rpc;
mod store;

use bridge::{Bridge, Request};
use serde_json::{Value, json};
use std::{borrow::Cow, env, fs, path::PathBuf, ptr, sync::mpsc, thread};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::{Icon, Window, WindowBuilder},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use wry::{
    NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtWindows, http::Response,
};

const HOME: &str = "https://orbs.localhost/";

fn resource(path: &str) -> Response<Cow<'static, [u8]>> {
    let (mime, data): (&str, &[u8]) = match path {
        "/" | "/index.html" => (
            "text/html; charset=utf-8",
            include_bytes!("../web/index.html"),
        ),
        "/css/style.css" => (
            "text/css; charset=utf-8",
            include_bytes!("../web/css/style.css"),
        ),
        "/js/bridge.js" => (
            "application/javascript; charset=utf-8",
            include_bytes!("../web/js/bridge.js"),
        ),
        "/js/i18n.js" => (
            "application/javascript; charset=utf-8",
            include_bytes!("../web/js/i18n.js"),
        ),
        "/js/app.js" => (
            "application/javascript; charset=utf-8",
            include_bytes!("../web/js/app.js"),
        ),
        "/assets/orbs-logo.png" => ("image/png", include_bytes!("../web/assets/orbs-logo.png")),
        "/favicon.ico" => ("image/x-icon", include_bytes!("../web/assets/orbs.ico")),
        _ => {
            return Response::builder()
                .status(404)
                .body(Cow::Borrowed(&[][..]))
                .unwrap();
        }
    };
    Response::builder().header("Content-Type",mime).header("Cache-Control", "no-store")
        .header("Content-Security-Policy", "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https://cdn.discordapp.com https://cdn.cloudflare.steamstatic.com https://shared.fastly.steamstatic.com; base-uri 'none'; form-action 'none'")
        .body(Cow::Borrowed(data)).unwrap()
}

enum Ui {
    Call(Request),
    Reply(u64, Value),
}

enum Work {
    Call(Request),
    Close(Option<LogicalSize<u32>>),
}

// Keep state changes ordered, with independent workers for the slow, read-only requests.
fn serve(mut bridge: Bridge, requests: mpsc::Receiver<Work>, ui: EventLoopProxy<Ui>) {
    while let Ok(message) = requests.recv() {
        match message {
            Work::Close(size) => {
                if let Some(size) = size {
                    bridge
                        .store
                        .save_window_size(size.width.into(), size.height.into());
                }
                break;
            }
            Work::Call(req)
                if matches!(
                    req.method.as_str(),
                    "discord_quest_snapshot" | "resolve_app"
                ) =>
            {
                let ui = ui.clone();
                let catalog = bridge.catalog.clone();
                thread::spawn(move || {
                    let result = if req.method == "resolve_app" {
                        catalog.resolve(req.text())
                    } else {
                        quests::snapshot()
                    };
                    let _ = ui.send_event(Ui::Reply(req.id, result));
                });
            }
            Work::Call(req) => {
                let result = bridge.call(&req);
                let _ = ui.send_event(Ui::Reply(req.id, result));
            }
        }
    }
}

fn window_action(window: &Window, action: &str) -> Value {
    match action {
        "drag" => {
            let _ = window.drag_window();
        }
        "maximize" => window.set_maximized(!window.is_maximized()),
        "minimize" => window.set_minimized(true),
        _ => return json!({"ok":false}),
    }
    json!({"ok":true,"maximized":window.is_maximized()})
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let dir =
        PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA introuvable")?).join("Orbs");
    fs::create_dir_all(&dir)?;
    let bridge = Bridge::new(dir.clone());
    let events = EventLoopBuilder::<Ui>::with_user_event().build();
    let screen = events
        .primary_monitor()
        .map(|monitor| monitor.size().to_logical::<f64>(monitor.scale_factor()))
        .unwrap_or(LogicalSize::new(1366.0, 900.0));
    let size = &bridge.store.settings["window"];
    let width = size["width"]
        .as_f64()
        .unwrap_or(1280.0)
        .max(960.0)
        .min(screen.width - 20.0);
    let height = size["height"]
        .as_f64()
        .unwrap_or(820.0)
        .max(600.0)
        .min(screen.height - 70.0);
    let icon = Icon::from_resource(1, None).ok();
    let window = WindowBuilder::new()
        .with_title("Orbs")
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_window_icon(icon.clone())
        .with_taskbar_icon(icon)
        .with_inner_size(LogicalSize::new(width, height))
        .with_min_inner_size(LogicalSize::new(width.min(960.0), height.min(600.0)))
        .with_visible(false)
        .build(&events)?;
    let mut context = WebContext::new(Some(dir.join("WebView2")));
    let ui = events.create_proxy();
    let web = WebViewBuilder::new_with_web_context(&mut context)
        .with_background_color((8, 8, 12, 255))
        .with_https_scheme(true)
        .with_custom_protocol("orbs".into(), |_, req| resource(req.uri().path()))
        .with_navigation_handler(|url| url == HOME)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_browser_accelerator_keys(false)
        .with_ipc_handler(move |msg| {
            if msg.uri() == HOME
                && msg.body().len() <= 1024 * 1024
                && let Ok(request) = serde_json::from_str::<Request>(msg.body())
            {
                let _ = ui.send_event(Ui::Call(request));
            }
        })
        .with_url("orbs://localhost/")
        .build(&window)?;
    let (sender, receiver) = mpsc::channel();
    let replies = events.create_proxy();
    let mut worker = Some(thread::spawn(move || serve(bridge, receiver, replies)));
    window.set_visible(true);

    events.run(move |event, _, control| {
        *control = ControlFlow::Wait;
        let response = match event {
            Event::UserEvent(Ui::Reply(id, value)) => Some((id, value)),
            Event::UserEvent(Ui::Call(req)) if req.method == "window_action" => {
                Some((req.id, window_action(&window, req.text())))
            }
            Event::UserEvent(Ui::Call(req)) if req.method != "quit" => {
                let _ = sender.send(Work::Call(req));
                None
            }
            Event::UserEvent(Ui::Call(_))
            | Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let size = window.inner_size();
                let saved = (!window.is_maximized() && size.width > 0 && size.height > 0)
                    .then(|| size.to_logical::<u32>(window.scale_factor()));
                window.set_visible(false);
                let _ = sender.send(Work::Close(saved));
                if let Some(handle) = worker.take() {
                    let _ = handle.join();
                }
                *control = ControlFlow::Exit;
                None
            }
            _ => None,
        };
        if let Some((id, value)) = response {
            let _ = web.evaluate_script(&format!("window.orbs.reply({id},{value});"));
        }
    });
}

fn main() {
    if let Err(error) = run() {
        let title: Vec<_> = "Orbs\0".encode_utf16().collect();
        let text:Vec<_> = format!("Impossible d’ouvrir Orbs.\n{error}\n\nVérifie Microsoft Edge WebView2 et l’accès au dossier de données.\0").encode_utf16().collect();
        // Both UTF-16 strings remain alive until the dialog is dismissed.
        unsafe {
            MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR);
        }
    }
}
