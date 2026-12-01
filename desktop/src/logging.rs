//! A tiny size-capped log file. Callers must only pass fixed messages and
//! error codes: project names, script names and secrets never go in the log.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::config::unix_now;

const MAX_LOG_BYTES: u64 = 256 * 1024;

pub struct Log {
    dir: PathBuf,
    guard: Mutex<()>,
}

impl Log {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, guard: Mutex::new(()) }
    }

    pub fn write(&self, message: &str) {
        let _guard = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        let file = self.dir.join("studiopresence.log");
        if fs::metadata(&file).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
            let _ = fs::rename(&file, self.dir.join("studiopresence.old.log"));
        }
        let _ = fs::create_dir_all(&self.dir);
        if let Ok(mut handle) = OpenOptions::new().create(true).append(true).open(&file) {
            let _ = writeln!(handle, "{} {}", unix_now(), message);
        }
    }
}
