//! Operating-system services. All Windows FFI outside the interface lives in
//! `windows.rs`; other systems get a small fallback so the core builds and its
//! tests run anywhere.

use std::io;
use std::time::Duration;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
pub use self::other::*;

/// A connected Discord IPC channel.
pub trait Pipe: Send {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Fills `buffer` or fails with `TimedOut` once `timeout` has passed.
    fn read_exact(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<()>;
    /// Cheap check that the other end still exists.
    fn alive(&mut self) -> bool;
}

/// Opens Discord IPC channels. Index 0-9 selects among running Discord clients.
pub trait Connector: Send {
    fn open(&mut self, index: u8) -> io::Result<Box<dyn Pipe>>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessStats {
    pub private_bytes: u64,
    pub working_set_bytes: u64,
    pub cpu_time: Duration,
}
