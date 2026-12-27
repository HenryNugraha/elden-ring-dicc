//! The settings in use. The overlay reads them every frame, F6 and the in-game menu change them,
//! and a moment later they are in dicc.ini.

use crate::config::Config;
use crate::log;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Holding a slider changes it many times a second, so saving waits until it stops.
const QUIET: Duration = Duration::from_millis(400);

static LIVE: Mutex<Config> = Mutex::new(Config::DEFAULT);
static CHANGED: OnceLock<Sender<()>> = OnceLock::new();

pub fn open(path: PathBuf) {
    let mut saved = Config::load(&path);
    *LIVE.lock().unwrap() = saved;
    let (sender, receiver) = channel();
    if CHANGED.set(sender).is_err() {
        return;
    }
    std::thread::spawn(move || {
        while receiver.recv().is_ok() {
            while receiver.recv_timeout(QUIET).is_ok() {}
            let config = now();
            match config.save(&path, &saved) {
                Ok(()) => saved = config,
                Err(why) => log::line(&format!("settings not saved: {why}")),
            }
        }
    });
}

pub fn now() -> Config {
    *LIVE.lock().unwrap()
}

pub fn change(edit: impl FnOnce(&mut Config)) {
    edit(&mut LIVE.lock().unwrap());
    if let Some(changed) = CHANGED.get() {
        let _ = changed.send(());
    }
}
