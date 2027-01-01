//! Orbs 5 pour Windows. Le fil principal s'occupe exclusivement de la fenêtre.
#![windows_subsystem = "windows"]
mod app;
mod catalog;
mod desktop;
mod process;
mod protocol;
mod quests;
mod rpc;
#[cfg(test)]
mod site_tests;
mod store;
mod updates;

fn main() {
    if let Err(error) = desktop::run() {
        desktop::startup_error(&error.to_string());
    }
}
