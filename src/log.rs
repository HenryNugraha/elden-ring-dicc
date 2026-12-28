//! Log file writer. Game threads only queue text; one background thread writes it.

use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static QUEUE: OnceLock<(Sender<String>, Instant)> = OnceLock::new();

pub fn open(path: &Path) {
    // Append, so relaunching the game never wipes the fight we wanted to read.
    let Ok(file) = OpenOptions::new().create(true).append(true).open(path) else { return };
    let (sender, receiver) = channel::<String>();
    if QUEUE.set((sender, Instant::now())).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let mut out = BufWriter::new(file);
        let _ = writeln!(out, "=== game started ===");
        loop {
            match receiver.recv_timeout(Duration::from_millis(250)) {
                Ok(text) => drop(writeln!(out, "{text}")),
                // Quiet moment: push what we have to disk, so a crash loses almost nothing.
                Err(RecvTimeoutError::Timeout) => drop(out.flush()),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
}

/// Nothing is written otherwise, so anything that takes work to put into words can be skipped.
pub fn on() -> bool {
    QUEUE.get().is_some()
}

pub fn line(text: &str) {
    if let Some((sender, start)) = QUEUE.get() {
        let _ = sender.send(format!("{:>9.3} {text}", start.elapsed().as_secs_f32()));
    }
}
