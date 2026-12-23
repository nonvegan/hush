#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use hush::instance::{self, Ask, Claim};
use hush::window::{self, Start};
use hush::{config::Paths, net::Net, requests::Requests, secret::Vault, startup};
use std::time::{Duration, Instant};

fn main() -> eframe::Result {
    let started = Instant::now();
    // Keeps other programs of the same user from reading this one's memory, and keeps
    // tokens out of crash dumps.
    #[cfg(target_os = "linux")]
    let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable);

    let Some(paths) = Paths::system() else {
        eprintln!("hush: can't tell where your home folder is");
        std::process::exit(1);
    };
    let said = |word: &str| std::env::args().any(|a| a == word);
    if said("--quit") {
        std::process::exit(i32::from(!instance::quit(&paths.data, Duration::from_secs(15))));
    }
    let background = said(startup::BACKGROUND);
    let instance = match instance::claim(&paths.data) {
        Claim::First(instance) => instance,
        Claim::Taken => {
            if !background && !instance::ask(&paths.data, Ask::Open) {
                eprintln!("hush: it runs already but doesn't answer");
                std::process::exit(1);
            }
            return Ok(());
        }
    };
    let timing = said("--timing").then_some(started);
    let mut net = Net::new();
    if timing.is_some() {
        net.requests = Requests::printed();
    }
    window::run(net, Vault::new(paths.config.clone()), paths, Start { instance, background, timing })
}
