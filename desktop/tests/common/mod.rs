#![allow(dead_code, clippy::field_reassign_with_default)]

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use studio_presence::app::Core;
use studio_presence::config::{Config, Paths};
use studio_presence::http::Request;
use studio_presence::platform::{Connector, Pipe};
use studio_presence::server;

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub fn temp_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("studiopresence-test-{}-{}-{}", std::process::id(), tag, COUNTER.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A config that has been through onboarding and is sharing.
pub fn sharing_config() -> Config {
    let mut config = Config::default();
    config.setup_complete = true;
    config.enabled = true;
    config
}

pub fn core_with(config: Config, tag: &str) -> Arc<Core> {
    Arc::new(Core::new(Paths::in_dir(&temp_dir(tag)), config, None))
}

/// Calls the router directly, the way the listener thread would.
pub fn call(core: &Core, method: &str, path: &str, token: Option<&str>, body: Value) -> (u16, Value) {
    let auth = token.map(|t| format!("Bearer {t}"));
    let mut headers = vec![("Host", "127.0.0.1:47821"), ("Content-Type", "application/json")];
    if let Some(auth) = auth.as_deref() {
        headers.push(("Authorization", auth));
    }
    let request = Request::new(method, path, &headers, body.to_string().as_bytes());
    let response = server::route(core, &request, Instant::now());
    (response.status, serde_json::from_str(&response.body).unwrap_or(Value::Null))
}

/// Pairs the way a user would: start pairing in the app, type the code in the plugin.
pub fn pair(core: &Core) -> String {
    let code = core.begin_pairing().unwrap();
    let (status, body) = call(core, "POST", "/v1/pair", None, json!({ "code": code }));
    assert_eq!(status, 200, "{body}");
    body["token"].as_str().unwrap().to_owned()
}

pub fn connect(core: &Core, token: &str, place: &str, place_id: u64) -> String {
    let (status, body) = call(
        core,
        "POST",
        "/v1/session/connect",
        Some(token),
        json!({ "protocol": 1, "plugin_version": "0.1.0", "place": { "place_name": place, "place_id": place_id } }),
    );
    assert_eq!(status, 200, "{body}");
    body["session_id"].as_str().unwrap().to_owned()
}

pub fn script_activity(session: &str, name: &str, line: u32, column: u32, editing: bool) -> Value {
    json!({
        "session_id": session,
        "activity": {
            "kind": "script",
            "active": true,
            "script": { "name": name, "class": "ModuleScript", "path": format!("ServerScriptService.{name}"), "line": line, "column": column, "total_lines": 240, "editing": editing }
        }
    })
}

/// Sends raw bytes to a listening server and returns the raw reply.
pub fn raw_http(port: u16, bytes: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    stream.write_all(bytes).unwrap();
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    reply
}

#[derive(Default)]
pub struct DiscordState {
    pub running: bool,
    pub reject_application: bool,
    /// Every SET_ACTIVITY received: `None` is a clear.
    pub activities: Vec<Option<Value>>,
    pub handshakes: u32,
    generation: u32,
}

/// Stands in for the Discord client's IPC endpoint.
#[derive(Clone, Default)]
pub struct MockDiscord(pub Arc<Mutex<DiscordState>>);

impl MockDiscord {
    pub fn running() -> Self {
        let mock = MockDiscord::default();
        mock.0.lock().unwrap().running = true;
        mock
    }

    pub fn set_running(&self, running: bool) {
        let mut state = self.0.lock().unwrap();
        state.running = running;
        state.generation += 1;
    }

    pub fn activities(&self) -> Vec<Option<Value>> {
        self.0.lock().unwrap().activities.clone()
    }

    pub fn last(&self) -> Option<Option<Value>> {
        self.0.lock().unwrap().activities.last().cloned()
    }

    /// Polls until `check` passes or two seconds elapse.
    pub fn wait_for(&self, check: impl Fn(&DiscordState) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if check(&self.0.lock().unwrap()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }
}

struct MockPipe {
    discord: MockDiscord,
    generation: u32,
    replies: VecDeque<u8>,
}

impl MockPipe {
    fn reply(&mut self, op: u32, payload: Value) {
        let body = payload.to_string().into_bytes();
        self.replies.extend(op.to_le_bytes());
        self.replies.extend((body.len() as u32).to_le_bytes());
        self.replies.extend(body);
    }
}

impl Pipe for MockPipe {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        if !self.alive() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let op = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let payload: Value = serde_json::from_slice(&bytes[8..]).unwrap();
        let mut state = self.discord.0.lock().unwrap();
        if op == 0 {
            state.handshakes += 1;
            let reject = state.reject_application;
            drop(state);
            if reject {
                self.reply(2, json!({ "code": 4000, "message": "Invalid Client ID" }));
            } else {
                self.reply(1, json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }));
            }
        } else {
            assert_eq!(payload["cmd"], "SET_ACTIVITY");
            assert!(payload["args"]["pid"].is_u64());
            state.activities.push(payload["args"].get("activity").cloned());
            drop(state);
            self.reply(1, json!({ "cmd": "SET_ACTIVITY", "nonce": payload["nonce"], "data": {} }));
        }
        Ok(())
    }

    fn read_exact(&mut self, buffer: &mut [u8], _timeout: Duration) -> io::Result<()> {
        if self.replies.len() < buffer.len() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        for byte in buffer.iter_mut() {
            *byte = self.replies.pop_front().unwrap();
        }
        Ok(())
    }

    fn alive(&mut self) -> bool {
        let state = self.discord.0.lock().unwrap();
        state.running && state.generation == self.generation
    }
}

impl Connector for MockDiscord {
    fn open(&mut self, index: u8) -> io::Result<Box<dyn Pipe>> {
        let state = self.0.lock().unwrap();
        // Only the third channel answers, as if two other Discord builds were closed.
        if !state.running || index != 2 {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(Box::new(MockPipe { discord: self.clone(), generation: state.generation, replies: VecDeque::new() }))
    }
}

pub fn no_idle() -> Option<Duration> {
    None
}

pub fn spawn_worker(core: &Arc<Core>, discord: &MockDiscord) -> std::thread::JoinHandle<()> {
    let core = Arc::clone(core);
    let connector = Box::new(discord.clone());
    std::thread::spawn(move || studio_presence::discord::run(core, connector, "123456789012345678", no_idle))
}
