use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use super::{Connector, Pipe, ProcessStats};

pub fn random_bytes(buffer: &mut [u8]) -> io::Result<()> {
    std::fs::File::open("/dev/urandom")?.read_exact(buffer)
}

/// No per-user protection API here; this build target exists for development and tests.
pub fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
    Ok(data.to_vec())
}

pub fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
    Ok(data.to_vec())
}

pub fn system_idle() -> Option<Duration> {
    None
}

pub fn process_stats() -> Option<ProcessStats> {
    None
}

struct UnixPipe(UnixStream);

impl Pipe for UnixPipe {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes)
    }

    fn read_exact(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<()> {
        self.0.set_read_timeout(Some(timeout))?;
        self.0.read_exact(buffer)
    }

    fn alive(&mut self) -> bool {
        self.0.take_error().map(|e| e.is_none()).unwrap_or(false)
    }
}

#[derive(Default)]
pub struct DiscordConnector;

impl Connector for DiscordConnector {
    fn open(&mut self, index: u8) -> io::Result<Box<dyn Pipe>> {
        let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let stream = UnixStream::connect(base.join(format!("discord-ipc-{index}")))?;
        Ok(Box::new(UnixPipe(stream)))
    }
}

pub fn system_uses_light_theme() -> bool {
    false
}

pub fn startup_enabled() -> bool {
    false
}

pub fn set_startup(_enabled: bool) -> io::Result<()> {
    Err(io::Error::other("only available on Windows"))
}

pub fn discord_available() -> bool {
    false
}

pub fn open_external(_target: &str) {}

pub fn https_get(_host: &str, _path: &str) -> io::Result<String> {
    Err(io::Error::other("only available on Windows"))
}

pub fn studio_window_titles() -> Vec<String> {
    Vec::new()
}

pub fn studio_plugins_dir() -> Option<std::path::PathBuf> {
    None
}
