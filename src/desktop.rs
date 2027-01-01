//! La fenêtre reçoit les événements Windows. Un fil traite les changements
//! d'état dans l'ordre et deux lecteurs indépendants servent les opérations
//! potentiellement lentes. L'interface n'attend jamais un téléchargement.
mod assets;
mod tray;
mod neon;
pub mod windows;
use crate::{
    app::App,
    catalog::Catalog,
    protocol::{Action, Request, failure},
    quests,
};
use serde_json::Value;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, SyncSender},
    thread,
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::Window,
};
pub use windows::startup_error;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

pub const HOME: &str = "https://orbs.localhost/";

pub(crate) enum Ui {
    Restore, TrayMenu, ExitTray,
    Progress(u64),
    Install(crate::updates::Package),
    Incoming(Request),
    Reply(u64, Value),
}

enum Work {
    Request(Request),
    Exit(Option<LogicalSize<u32>>),
}

fn profile_dir() -> io::Result<PathBuf> {
    let base =
        env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("LOCALAPPDATA introuvable"))?;
    let dir = PathBuf::from(base).join("Orbs");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn browser(
    window: &Window,
    profile: &Path,
    events: EventLoopProxy<Ui>,
) -> wry::Result<(WebContext, WebView)> {
    let mut context = WebContext::new(Some(profile.join("WebView2")));
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_background_color((8, 8, 12, 255))
        .with_custom_protocol("orbs".into(), |_, request| {
            assets::serve(request.uri().path())
        })
        .with_https_scheme(true)
        .with_navigation_handler(|url| url == HOME)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_browser_accelerator_keys(false)
        .with_ipc_handler(move |message| {
            if let Some(request) = Request::parse(&message.uri().to_string(), message.body()) {
                let _ = events.send_event(Ui::Incoming(request));
            }
        })
        .with_url("orbs://localhost/")
        .build(window)?;
    Ok((context, view))
}

fn read_queue(
    name: &str,
    catalog: Catalog,
    events: EventLoopProxy<Ui>,
) -> io::Result<SyncSender<Request>> {
    let (sender, inbox) = mpsc::sync_channel::<Request>(2);
    thread::Builder::new().name(name.into()).spawn(move || {
        for req in inbox {
            let value = match req.method {
                Action::Steam => crate::catalog::steam(req.first()),
                Action::ResolveApp => catalog.resolve(req.text()),
                Action::DiscordQuestSnapshot => quests::snapshot(&catalog),
                _ => failure("invalid_request"),
            };
            if events.send_event(Ui::Reply(req.id, value)).is_err() {
                break;
            }
        }
    })?;
    Ok(sender)
}

fn dispatch(
    mut app: App,
    events: EventLoopProxy<Ui>,
) -> io::Result<(mpsc::Sender<Work>, thread::JoinHandle<()>)> {
    let (sender, inbox) = mpsc::channel();
    let quests = read_queue("orbs-quests", app.catalog.clone(), events.clone())?;
    let resolver = read_queue("orbs-resolve", app.catalog.clone(), events.clone())?;
    let thread = thread::Builder::new()
        .name("orbs-core".into())
        .spawn(move || {
            for job in inbox {
                let req = match job {
                    Work::Exit(size) => {
                        if let Some(size) = size {
                            app.profile
                                .save_window_size(size.width.into(), size.height.into());
                        }
                        break;
                    }
                    Work::Request(request) => request,
                };
                let id = req.id;
                let response = match req.method {
                    Action::Steam | Action::ResolveApp | Action::DiscordQuestSnapshot => {
                        let queue = if req.method != Action::DiscordQuestSnapshot {
                            &resolver
                        } else {
                            &quests
                        };
                        if queue.try_send(req).is_ok() {
                            continue;
                        }
                        failure("busy")
                    }
                    _ => app.handle(&req),
                };
                let _ = events.send_event(Ui::Reply(id, response));
            }
        })?;
    Ok((sender, thread))
}

fn reply(browser: &WebView, id: u64, value: Value) {
    // Le numéro est entier et la charge utile est transmise comme une chaîne
    // JSON échappée. Une valeur fournie par le catalogue reste une donnée.
    let encoded = Value::String(value.to_string());
    let _ = browser.evaluate_script(&format!("window.orbs?.reply({id},JSON.parse({encoded}))"));
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let dir = profile_dir()?;
    let app = App::open(dir.clone())?;
    let events = EventLoopBuilder::<Ui>::with_user_event().build();
    let window = windows::create(&events, &app.profile.settings)?;
    let (context, web) = browser(&window, &dir, events.create_proxy())?;
    let mut prefs=app.profile.settings.clone();
    let proxy=events.create_proxy();
    let mut tray=tray::Tray::new(&window,proxy.clone());
    let (sender, handle) = dispatch(app, events.create_proxy())?;
    let updater = crate::updates::worker(events.create_proxy());
    let mut installation = None;
    let mut worker = Some(handle);
    let mut decoration = neon::Decoration::default();
    window.set_visible(true);

    events.run(move |event, _, flow| {
        // Garder le contexte de navigation en mémoire pendant toute la fenêtre.
        let _keep_alive = &context;
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(Ui::Progress(n))=>{let _=web.evaluate_script(&format!("window.orbsProgress?.({n})"));}
            Event::UserEvent(Ui::Incoming(message)) if message.method==Action::Healthy=>{
                crate::updates::healthy();
                reply(&web,message.id,serde_json::json!({"ok":true,"recovery":std::env::var_os("ORBS_RECOVERY").is_some()}));
            }
            Event::UserEvent(Ui::Incoming(message)) if matches!(message.method,Action::Updates|Action::Download|Action::ApplyUpdate)=>{
                let id=message.id;
                if updater.try_send(message).is_err(){reply(&web,id,failure("busy"));}
            }
            Event::UserEvent(Ui::Install(package))=>{
                installation=Some(package);
                window.set_visible(false);
                let actual=window.inner_size();
                let size=(!window.is_maximized() && actual.width>0 && actual.height>0).then(||actual.to_logical::<u32>(window.scale_factor()));
                let _=sender.send(Work::Exit(size));
                if let Some(handle)=worker.take(){let _=handle.join();}
                *flow=ControlFlow::Exit;
            }
            Event::LoopDestroyed=>{
                tray.remove();
                if let Some(package)=installation.take(){
                    if let Err(error)=crate::updates::install(package){windows::startup_error(&error.to_string());}
                }
            }
            Event::UserEvent(Ui::Incoming(message)) if message.method == Action::Ears => {
                decoration.configure(message.first(), &window);
                reply(&web, message.id, serde_json::json!({"ok":true}));
            }
            Event::WindowEvent {
                event: WindowEvent::Moved(_) | WindowEvent::Resized(_),
                ..
            } => decoration.refresh(&window),
            Event::MainEventsCleared => decoration.tick(&window),
            Event::UserEvent(Ui::Reply(id, data)) => {
                if data["settings"]["close_to_tray"].is_boolean(){prefs=data["settings"].clone();}
                reply(&web, id, data);
            }
            Event::UserEvent(Ui::Restore)=>{tray.restore(&window);decoration.refresh(&window);}
            Event::UserEvent(Ui::TrayMenu)=>{
                match tray.menu(prefs["lang"].as_str().unwrap_or("fr")){
                    1=>{tray.restore(&window);decoration.refresh(&window);}
                    2=>{let _=proxy.send_event(Ui::ExitTray);}
                    _=>{}
                }
            }
            Event::UserEvent(Ui::Incoming(request)) if request.method == Action::Window => {
                reply(&web, request.id, windows::action(&window, request.text()));
            }
            Event::UserEvent(Ui::Incoming(request)) if request.method != Action::Quit => {
                let id = request.id;
                if sender.send(Work::Request(request)).is_err() {
                    reply(&web, id, failure("unavailable"));
                }
            }
            Event::UserEvent(Ui::Incoming(_)) | Event::WindowEvent {event:WindowEvent::CloseRequested,..}
                if prefs["close_to_tray"].as_bool().unwrap_or(true) && tray.hide(&window) => {
                    decoration.refresh(&window);
                }
            Event::UserEvent(Ui::ExitTray) | Event::UserEvent(Ui::Incoming(_))
            | Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let actual = window.inner_size();
                let save = (!window.is_maximized() && actual.width > 0 && actual.height > 0)
                    .then(|| actual.to_logical::<u32>(window.scale_factor()));
                window.set_visible(false);
                let _ = sender.send(Work::Exit(save));
                if let Some(handle) = worker.take() {
                    let _ = handle.join();
                }
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
        if *flow == ControlFlow::Wait {
            if let Some(at) = decoration.next() {
                *flow = ControlFlow::WaitUntil(at);
            }
        }
    });
}
