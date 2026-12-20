//! Un seul fil surveille toutes les sessions. Les lectures réseau, le navigateur
//! et les calculs du catalogue ne peuvent pas retarder les minuteurs.
mod options;
mod session;
#[cfg(test)]
mod tests;

use chrono::Utc;
use options::Timer;
pub use options::options;
use serde_json::Value;
use session::Session;
use std::{
    io,
    path::PathBuf,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};

struct Pool {
    dir: PathBuf,
    items: Vec<Session>,
}

type Job = Box<dyn FnOnce(&mut Pool) + Send>;
enum Event {
    Run(Job),
    Quit,
}

impl Pool {
    fn prune(&mut self) {
        let now = Utc::now();
        self.items.retain_mut(|session| session.live(now));
    }
    fn delay(&self) -> Duration {
        let now = Utc::now();
        self.items
            .iter()
            .filter_map(|s| s.end)
            .min()
            .map(|at| (at - now).to_std().unwrap_or_default())
            .unwrap_or(Duration::MAX)
            .min(Duration::from_secs(1))
    }

    fn listen(mut self, inbox: mpsc::Receiver<Event>) {
        loop {
            self.prune();
            // Ne pas réveiller ce fil à vide. Pour une session active, réévaluer
            // l'heure après une sortie de veille ou un changement d'horloge.
            let event = if self.items.is_empty() {
                inbox.recv().ok()
            } else {
                match inbox.recv_timeout(self.delay()) {
                    Ok(msg) => Some(msg),
                    Err(RecvTimeoutError::Disconnected) => None,
                    Err(RecvTimeoutError::Timeout) => continue,
                }
            };
            let Some(Event::Run(task)) = event else { break };
            self.prune();
            task(&mut self);
        }
    }
}

pub struct Sessions {
    commands: mpsc::Sender<Event>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Sessions {
    pub fn new(dir: PathBuf) -> io::Result<Self> {
        let (commands, receiver) = mpsc::channel();
        let pool = Pool { dir, items: vec![] };
        let thread = thread::Builder::new()
            .name("orbs-sessions".into())
            .spawn(move || pool.listen(receiver))?;
        Ok(Self {
            commands,
            thread: Some(thread),
        })
    }

    /// Une réponse correspond exactement à la commande envoyée. L'appelant
    /// n'a jamais besoin de verrouiller un processus ou une liste de sessions.
    fn apply<T: Send + 'static>(
        &self,
        task: impl FnOnce(&mut Pool) -> T + Send + 'static,
    ) -> Result<T, String> {
        const CLOSED: &str = "Le gestionnaire de sessions est fermé.";
        let (tx, rx) = mpsc::sync_channel(1);
        let work = Box::new(move |pool: &mut Pool| {
            let _ = tx.send(task(pool));
        });
        self.commands.send(Event::Run(work)).map_err(|_| CLOSED)?;
        rx.recv().map_err(|_| CLOSED.to_owned())
    }
    pub fn start(&self, data: Value, settings: Value) -> Result<Value, String> {
        self.apply(move |pool| {
            let session = Session::open(&pool.dir, &data, &settings)?;
            let info = session.info();
            pool.items.push(session);
            Ok(info)
        })?
    }

    pub fn schedule(&self, id: &str, payload: &Value) -> Result<(), String> {
        let timer = Timer::parse(payload)?;
        let id = id.to_owned();
        self.apply(move |pool| {
            pool.items
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or("Session déjà arrêtée.")?
                .reschedule(timer)
        })?
    }

    pub fn active(&self) -> Vec<Value> {
        self.apply(|pool| pool.items.iter().map(Session::info).collect())
            .unwrap_or_default()
    }

    pub fn stop(&self, id: Option<&str>) -> Result<usize, String> {
        let target = id.map(str::to_owned);
        self.apply(move |pool| {
            let count = pool.items.len();
            pool.items
                .retain(|s| target.as_ref().is_some_and(|id| id != &s.id));
            count - pool.items.len()
        })
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        let _ = self.commands.send(Event::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
