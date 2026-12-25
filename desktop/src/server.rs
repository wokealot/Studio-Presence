//! Loopback HTTP API used by the Studio plugin.

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::app::{Core, ServerStatus, State};
use crate::brand;
use crate::config::unix_now;
use crate::http::{self, ReadError, Request, Response};
use crate::protocol::*;
use crate::security::{self, PairOutcome};

const IO_TIMEOUT: Duration = Duration::from_secs(2);

fn json<T: Serialize>(status: u16, body: &T) -> Response {
    Response { status, body: serde_json::to_string(body).unwrap_or_else(|_| String::from("{}")) }
}

fn error(status: u16, code: &str, message: &str) -> Response {
    json(status, &ErrorResponse { error: code, message })
}

fn parse<T: DeserializeOwned>(request: &Request) -> Result<T, Response> {
    serde_json::from_slice(&request.body).map_err(|e| {
        if e.is_syntax() || e.is_eof() {
            error(400, "invalid_json", "The request body is not valid JSON.")
        } else {
            error(400, "invalid_payload", "The request body does not match the protocol.")
        }
    })
}

/// Only loopback host names are accepted, which defeats DNS rebinding.
fn host_is_loopback(request: &Request) -> bool {
    let Some(host) = request.header("host") else {
        return false;
    };
    let name = host.rsplit_once(':').map_or(host, |(name, port)| if port.bytes().all(|b| b.is_ascii_digit()) { name } else { host });
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

fn authorized(request: &Request, token: Option<&str>) -> bool {
    let (Some(token), Some(header)) = (token, request.header("authorization")) else {
        return false;
    };
    header.strip_prefix("Bearer ").is_some_and(|given| security::constant_time_eq(given.trim().as_bytes(), token.as_bytes()))
}

/// Handles one request. Pure with respect to I/O so it can be driven directly by tests.
pub fn route(core: &Core, request: &Request, now: Instant) -> Response {
    let response = route_inner(core, request, now);
    if response.1 {
        core.changed();
    }
    response.0
}

fn route_inner(core: &Core, request: &Request, now: Instant) -> (Response, bool) {
    let mut state = core.lock();
    // The settings window polls while it is open, so its authenticated requests
    // are not counted against the plugin's rate limit.
    let from_ui = request.path.starts_with("/ui/v1/")
        && request.header("origin").is_none()
        && host_is_loopback(request)
        && authorized(request, state.ui_token.as_deref());
    if !from_ui && !state.limiter.allow(now) {
        return (error(429, "rate_limited", "Too many requests."), false);
    }
    // Browsers attach Origin to cross-site requests; the Studio plugin never does.
    if request.header("origin").is_some() || !host_is_loopback(request) {
        return (error(403, "forbidden", "Only the local Studio plugin may connect."), false);
    }
    let method = request.method.as_str();
    let path = request.path.as_str();
    if (method, path) == ("GET", "/v1/health") {
        let body =
            HealthResponse { app: brand::APP_SLUG, version: brand::APP_VERSION, protocol_min: PROTOCOL_MIN, protocol_max: PROTOCOL_MAX };
        return (json(200, &body), false);
    }
    if path.starts_with("/ui/v1/") {
        if !from_ui {
            return (error(401, "unauthorized", "Not the settings window."), false);
        }
        drop(state);
        let response = match (method, path) {
            ("GET", "/ui/v1/state") => json(200, &crate::uiapi::state(core)),
            ("POST", "/ui/v1/config") => match serde_json::from_slice::<serde_json::Value>(&request.body) {
                Ok(value) => match crate::uiapi::set_config(core, value) {
                    Ok(()) => json(200, &crate::uiapi::state(core)),
                    Err(message) => error(400, "invalid_config", &message),
                },
                Err(_) => error(400, "invalid_json", "The request body is not valid JSON."),
            },
            ("POST", "/ui/v1/action") => match serde_json::from_slice::<serde_json::Value>(&request.body) {
                Ok(value) => match crate::uiapi::action(core, &value) {
                    Ok(()) => json(200, &crate::uiapi::state(core)),
                    Err(message) => error(400, "action_failed", &message),
                },
                Err(_) => error(400, "invalid_json", "The request body is not valid JSON."),
            },
            _ => error(404, "not_found", "Unknown endpoint."),
        };
        return (response, false);
    }
    let known = matches!(
        path,
        "/v1/pair"
            | "/v1/session/connect"
            | "/v1/session/activity"
            | "/v1/session/heartbeat"
            | "/v1/session/disconnect"
            | "/v1/playtest"
            | "/v1/settings"
    );
    if !known {
        return (error(404, "not_found", "Unknown endpoint."), false);
    }
    if method != "POST" {
        return (error(405, "method_not_allowed", "Use POST."), false);
    }
    if !request.header("content-type").is_some_and(|v| v.to_ascii_lowercase().starts_with("application/json")) {
        return (error(415, "unsupported_media_type", "Send application/json."), false);
    }

    if path == "/v1/pair" {
        let body: PairRequest = match parse(request) {
            Ok(body) => body,
            Err(response) => return (response, false),
        };
        return match state.pairing.verify(&body.code, now) {
            PairOutcome::Accepted => {
                let Ok(token) = security::random_hex(32) else {
                    return (error(500, "internal", "Could not create a token."), false);
                };
                if security::store_token(&core.paths, &token).is_err() {
                    core.log.write("could not store the pairing token");
                }
                state.token = Some(token.clone());
                state.sessions.clear();
                core.log.write("plugin paired");
                (json(200, &PairResponse { token }), true)
            }
            PairOutcome::Rejected => (error(403, "invalid_code", "That pairing code is not correct."), true),
            PairOutcome::NotActive => {
                (error(409, "pairing_not_active", "Open the desktop app and choose Pair plugin to get a code."), false)
            }
        };
    }

    if !authorized(request, state.token.as_deref()) {
        return (error(401, "unauthorized", "This plugin is not paired with the desktop app."), false);
    }
    let unix = unix_now();
    macro_rules! body {
        ($ty:ty) => {
            match parse::<$ty>(request) {
                Ok(body) => body,
                Err(response) => return (response, false),
            }
        };
    }
    let unknown_session = || (error(404, "unknown_session", "The session expired. Connect again."), false);

    match path {
        "/v1/session/connect" => {
            let body = body!(ConnectRequest);
            if !(PROTOCOL_MIN..=PROTOCOL_MAX).contains(&body.protocol) {
                let message = if body.protocol > PROTOCOL_MAX {
                    "The plugin is newer than the desktop app. Update the desktop app."
                } else {
                    "The plugin is too old for the desktop app. Update the plugin."
                };
                return (error(426, "protocol_unsupported", message), false);
            }
            let Ok(id) = security::random_hex(16) else {
                return (error(500, "internal", "Could not create a session."), false);
            };
            let version = clean_text(Some(body.plugin_version), 24).unwrap_or_default();
            state.rt.plugin_version = Some(version.clone());
            state.sessions.connect(id.clone(), body.place.sanitized(), version, body.activity.sanitized(), now, unix);
            let response = ConnectResponse {
                session_id: id,
                heartbeat_seconds: state.config.tuning.heartbeat_secs,
                cursor_debounce_ms: state.config.tuning.cursor_debounce_ms,
                sync: state.sync(now),
            };
            (json(200, &response), true)
        }
        "/v1/session/activity" => {
            let body = body!(ActivityRequest);
            let State { config, sessions, .. } = &mut *state;
            let Some(session) = sessions.get_mut(&body.session_id) else {
                return unknown_session();
            };
            if let Some(place) = body.place {
                session.place = place.sanitized();
            }
            session.apply_report(body.activity.sanitized(), now, unix, config);
            (json(200, &SyncResponse { sync: state.sync(now) }), true)
        }
        "/v1/session/heartbeat" => {
            let body = body!(SessionRequest);
            let Some(session) = state.sessions.get_mut(&body.session_id) else {
                return unknown_session();
            };
            session.last_seen = now;
            (json(200, &SyncResponse { sync: state.sync(now) }), false)
        }
        "/v1/session/disconnect" => {
            let body = body!(SessionRequest);
            let removed = state.sessions.remove(&body.session_id);
            if removed && state.sessions.is_empty() {
                state.rt.urgent = true;
            }
            (json(200, &serde_json::json!({ "ok": true })), removed)
        }
        "/v1/playtest" => {
            let body = body!(PlaytestRequest);
            let State { config, sessions, .. } = &mut *state;
            let matched = sessions.set_playtest(&body.place.sanitized(), body.mode, now, unix, config);
            (json(200, &serde_json::json!({ "matched": matched })), matched)
        }
        _ => {
            let body = body!(SettingsRequest);
            if body.enabled == Some(true) && !state.config.setup_complete {
                return (error(409, "setup_required", "Finish setup in the desktop app before sharing."), false);
            }
            let mut config = state.config.clone();
            if let Some(enabled) = body.enabled {
                config.enabled = enabled;
            }
            if let Some(privacy_mode) = body.privacy_mode {
                config.privacy.privacy_mode = privacy_mode;
            }
            let changed = config != state.config;
            drop(state);
            if changed {
                core.update_config(|current| *current = config);
            }
            let state = core.lock();
            (json(200, &SyncResponse { sync: state.sync(now) }), false)
        }
    }
}

fn serve(core: &Core, mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_nodelay(true);
    let response = match http::read_request(&mut stream) {
        Ok(request) => route(core, &request, Instant::now()),
        Err(ReadError::TooLarge) => error(413, "too_large", "The request is too large."),
        Err(ReadError::Malformed) => error(400, "malformed", "The request is not valid HTTP."),
        Err(ReadError::Timeout) => error(408, "timeout", "The request took too long."),
        Err(ReadError::Closed) => return,
    };
    let _ = http::write_response(&mut stream, &response);
}

pub struct ServerHandle {
    stop: Arc<AtomicBool>,
    port: u16,
    thread: Option<JoinHandle<()>>,
}

impl ServerHandle {
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Stops accepting and waits for the listener thread to finish.
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Unblocks the accept call.
        let _ = TcpStream::connect_timeout(&SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port).into(), Duration::from_millis(500));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Binds 127.0.0.1 only and serves requests one at a time on a single thread.
/// `port` 0 asks the system for a free port (used by tests).
pub fn start(core: Arc<Core>, port: u16) -> io::Result<ServerHandle> {
    let listener = match TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)) {
        Ok(listener) => listener,
        Err(e) => {
            let reason = if e.kind() == io::ErrorKind::AddrInUse {
                format!("port {port} is already in use by another program")
            } else {
                format!("could not open port {port}")
            };
            core.lock().rt.server = ServerStatus::Failed(reason);
            core.log.write("local server failed to start");
            core.notify_ui();
            return Err(e);
        }
    };
    let port = listener.local_addr()?.port();
    let stop = Arc::new(AtomicBool::new(false));
    core.lock().rt.server = ServerStatus::Listening(port);
    core.notify_ui();
    let thread_stop = Arc::clone(&stop);
    let thread_core = Arc::clone(&core);
    let thread = thread::Builder::new().name("http".into()).stack_size(256 * 1024).spawn(move || {
        for stream in listener.incoming() {
            if thread_stop.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(stream) = stream {
                serve(&thread_core, stream);
            }
        }
        thread_core.lock().rt.server = ServerStatus::Stopped;
    })?;
    Ok(ServerHandle { stop, port, thread: Some(thread) })
}
