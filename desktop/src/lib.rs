//! StudioPresence companion core.
//!
//! Everything in this library is platform independent except `platform`,
//! which isolates the operating-system calls. The Windows interface lives in
//! the binary crate.

pub mod app;
pub mod brand;
pub mod canvas;
pub mod config;
pub mod discord;
pub mod formatter;
pub mod http;
pub mod logging;
pub mod platform;
pub mod presence;
pub mod privacy;
pub mod protocol;
pub mod security;
pub mod server;
pub mod sessions;
pub mod uiapi;
pub mod updates;
