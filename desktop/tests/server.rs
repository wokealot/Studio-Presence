#![allow(clippy::field_reassign_with_default)]

mod common;

use std::time::Instant;

use common::*;
use serde_json::json;
use studio_presence::http::{Request, MAX_BODY_BYTES};
use studio_presence::server;

#[test]
fn disconnecting_the_last_studio_window_requests_an_urgent_clear() {
    let core = core_with(sharing_config(), "disconnect");
    let token = pair(&core);
    let first = connect(&core, &token, "First", 1);
    let last = connect(&core, &token, "Last", 2);
    core.lock().rt.urgent = false;

    assert_eq!(call(&core, "POST", "/v1/session/disconnect", Some(&token), json!({ "session_id": first })).0, 200);
    assert!(!core.lock().rt.urgent);
    assert_eq!(call(&core, "POST", "/v1/session/disconnect", Some(&token), json!({ "session_id": last })).0, 200);
    let state = core.lock();
    assert!(state.sessions.is_empty());
    assert!(state.rt.urgent);
}

#[test]
fn health_needs_no_authentication_and_reveals_little() {
    let core = core_with(sharing_config(), "health");
    let (status, body) = call(&core, "GET", "/v1/health", None, json!(null));
    assert_eq!(status, 200);
    assert_eq!(body["app"], "studiopresence");
    assert_eq!(body.as_object().unwrap().len(), 4);
}

#[test]
fn endpoints_require_the_paired_token() {
    let core = core_with(sharing_config(), "auth");
    let place = json!({ "protocol": 1, "plugin_version": "0.1.0", "place": {} });
    assert_eq!(call(&core, "POST", "/v1/session/connect", None, place.clone()).0, 401);
    assert_eq!(call(&core, "POST", "/v1/session/connect", Some("guess"), place.clone()).0, 401);
    let token = pair(&core);
    assert_eq!(call(&core, "POST", "/v1/session/connect", Some("guess"), place.clone()).0, 401);
    assert_eq!(call(&core, "POST", "/v1/session/connect", Some(&token), place).0, 200);
}

#[test]
fn pairing_needs_an_active_code_and_rejects_wrong_ones() {
    let core = core_with(sharing_config(), "pair");
    let (status, body) = call(&core, "POST", "/v1/pair", None, json!({ "code": "123456" }));
    assert_eq!((status, body["error"].as_str()), (409, Some("pairing_not_active")));
    let code = core.begin_pairing().unwrap();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    assert_eq!(call(&core, "POST", "/v1/pair", None, json!({ "code": wrong })).0, 403);
    let (status, body) = call(&core, "POST", "/v1/pair", None, json!({ "code": code }));
    assert_eq!(status, 200);
    assert_eq!(body["token"].as_str().unwrap().len(), 64);
    // The code cannot be replayed.
    assert_eq!(call(&core, "POST", "/v1/pair", None, json!({ "code": code })).0, 409);
}

#[test]
fn re_pairing_invalidates_the_old_token_and_reset_removes_it() {
    let core = core_with(sharing_config(), "repair");
    let first = pair(&core);
    let second = pair(&core);
    assert_ne!(first, second);
    assert_eq!(call(&core, "POST", "/v1/session/heartbeat", Some(&first), json!({ "session_id": "x" })).0, 401);
    core.reset_pairing();
    assert_eq!(call(&core, "POST", "/v1/session/heartbeat", Some(&second), json!({ "session_id": "x" })).0, 401);
}

#[test]
fn browser_style_requests_are_refused() {
    let core = core_with(sharing_config(), "origin");
    let token = pair(&core);
    let auth = format!("Bearer {token}");
    let body = br#"{"session_id":"x"}"#;
    let with_origin = Request::new(
        "POST",
        "/v1/session/heartbeat",
        &[("Host", "127.0.0.1:47821"), ("Content-Type", "application/json"), ("Authorization", &auth), ("Origin", "https://evil.example")],
        body,
    );
    assert_eq!(server::route(&core, &with_origin, Instant::now()).status, 403);
    let rebinding = Request::new(
        "POST",
        "/v1/session/heartbeat",
        &[("Host", "evil.example:47821"), ("Content-Type", "application/json"), ("Authorization", &auth)],
        body,
    );
    assert_eq!(server::route(&core, &rebinding, Instant::now()).status, 403);
    let form = Request::new(
        "POST",
        "/v1/session/heartbeat",
        &[("Host", "localhost:47821"), ("Content-Type", "text/plain"), ("Authorization", &auth)],
        body,
    );
    assert_eq!(server::route(&core, &form, Instant::now()).status, 415);
    let preflight = Request::new("OPTIONS", "/v1/session/heartbeat", &[("Host", "127.0.0.1:47821")], b"");
    let response = server::route(&core, &preflight, Instant::now());
    assert_eq!(response.status, 405);
}

#[test]
fn invalid_payloads_are_rejected_without_side_effects() {
    let core = core_with(sharing_config(), "payload");
    let token = pair(&core);
    let post = |path: &str, raw: &[u8]| {
        let auth = format!("Bearer {token}");
        let request =
            Request::new("POST", path, &[("Host", "127.0.0.1:1"), ("Content-Type", "application/json"), ("Authorization", &auth)], raw);
        let response = server::route(&core, &request, Instant::now());
        (response.status, response.body)
    };
    assert_eq!(post("/v1/session/connect", b"{not json").0, 400);
    assert!(post("/v1/session/connect", b"{not json").1.contains("invalid_json"));
    assert!(post("/v1/session/connect", b"[]").1.contains("invalid_payload"));
    assert!(post("/v1/session/connect", br#"{"protocol":"one","plugin_version":"1","place":{}}"#).1.contains("invalid_payload"));
    // Unknown fields are refused, so source code can never ride along unnoticed.
    assert_eq!(post("/v1/session/connect", br#"{"protocol":1,"plugin_version":"1","place":{},"source":"print(1)"}"#).0, 400);
    assert_eq!(post("/v1/session/connect", br#"{"protocol":99,"plugin_version":"1","place":{}}"#).0, 426);
    assert_eq!(post("/v1/session/connect", br#"{"protocol":0,"plugin_version":"1","place":{}}"#).0, 426);
    assert_eq!(post("/v1/session/activity", br#"{"session_id":"nope","activity":{}}"#).0, 404);
    assert_eq!(post("/v1/nope", b"{}").0, 404);
    assert_eq!(core.lock().sessions.len(), 0);
}

#[test]
fn text_from_the_plugin_is_sanitised() {
    let core = core_with(sharing_config(), "sanitise");
    let token = pair(&core);
    let long = "x".repeat(5000);
    let (status, _) = call(
        &core,
        "POST",
        "/v1/session/connect",
        Some(&token),
        json!({ "protocol": 1, "plugin_version": "0.1.0", "place": { "place_name": format!("Bad\u{0}\nName{long}") } }),
    );
    assert_eq!(status, 200);
    let state = core.lock();
    let name = state.sessions.iter().next().unwrap().place.place_name.clone().unwrap();
    assert!(name.starts_with("BadName") && name.chars().count() == 100);
}

#[test]
fn requests_are_rate_limited() {
    let core = core_with(sharing_config(), "rate");
    let now = Instant::now();
    let request = Request::new("GET", "/v1/health", &[("Host", "127.0.0.1:1")], b"");
    let statuses: Vec<u16> = (0..80).map(|_| server::route(&core, &request, now).status).collect();
    assert_eq!(statuses.iter().filter(|s| **s == 200).count(), 60);
    assert!(statuses.contains(&429));
}

#[test]
fn enabling_from_the_plugin_requires_finished_setup() {
    let mut config = sharing_config();
    config.setup_complete = false;
    config.enabled = false;
    let core = core_with(config, "consent");
    let token = pair(&core);
    let (status, body) = call(&core, "POST", "/v1/settings", Some(&token), json!({ "enabled": true }));
    assert_eq!((status, body["error"].as_str()), (409, Some("setup_required")));
    assert!(!core.lock().config.enabled);
    let (status, body) = call(&core, "POST", "/v1/settings", Some(&token), json!({ "privacy_mode": true }));
    assert_eq!(status, 200);
    assert_eq!(body["sync"]["privacy_mode"], true);
    assert_eq!(body["sync"]["policy"]["send_script_names"], false);
}

#[test]
fn real_socket_round_trip_and_limits() {
    let core = core_with(sharing_config(), "socket");
    let handle = server::start(core.clone(), 0).unwrap();
    let port = handle.port();
    let reply = raw_http(port, format!("GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes());
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert!(!reply.to_lowercase().contains("access-control"));
    let reply = raw_http(port, format!("GET /v1/health HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n").as_bytes());
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert!(!reply.to_lowercase().contains("access-control"));
    let oversized = format!(
        "POST /v1/pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        MAX_BODY_BYTES + 1
    );
    assert!(raw_http(port, oversized.as_bytes()).starts_with("HTTP/1.1 413"));
    assert!(raw_http(port, b"garbage\r\n\r\n").starts_with("HTTP/1.1 400"));
    // A client that never finishes its request is timed out rather than blocking the server forever.
    assert!(raw_http(port, b"POST /v1/pair HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc").starts_with("HTTP/1.1 408"));
    // A second listener on the same port is a reported conflict, not a crash.
    assert!(server::start(core.clone(), port).is_err());
    handle.stop();
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}
