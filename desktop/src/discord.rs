//! Discord Rich Presence over the local IPC channel.
//!
//! Three layers: `Client` speaks the framed JSON protocol over a `Pipe`,
//! `Publisher` decides whether an update may be sent (deduplication and rate
//! limiting), and `run` is the worker loop that ties both to the app state.
//! The worker sleeps on a condition variable and only wakes for an event or a
//! known deadline, so it uses no CPU while nothing changes.

use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::app::{Core, DiscordStatus, Published};
use crate::config::unix_now;
use crate::platform::{Connector, Pipe};
use crate::presence::{Desired, Env};

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;
const MAX_FRAME_BYTES: usize = 64 * 1024;
const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
const PIPE_COUNT: u8 = 10;

/// Discord accepts at most five presence updates per twenty seconds.
pub const RATE_WINDOW: Duration = Duration::from_secs(20);
pub const RATE_WINDOW_UPDATES: usize = 5;
pub const BACKOFF_START: Duration = Duration::from_secs(1);
pub const BACKOFF_MAX: Duration = Duration::from_secs(10);
const LIVENESS_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub enum RpcError {
    /// No Discord client is listening on any IPC channel.
    NotRunning,
    /// Discord closed the handshake because it does not know the application ID.
    InvalidApplicationId,
    /// The connection broke; reconnect.
    Io(io::Error),
    /// Discord answered with something unexpected.
    Protocol(&'static str),
    /// Discord understood the command and refused it.
    Rejected { code: i64, message: String },
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RpcError::NotRunning => write!(f, "Discord is not running"),
            RpcError::InvalidApplicationId => write!(f, "Discord rejected the application ID"),
            RpcError::Io(e) => write!(f, "connection to Discord lost ({})", e.kind()),
            RpcError::Protocol(what) => write!(f, "unexpected reply from Discord: {what}"),
            RpcError::Rejected { code, message } => write!(f, "Discord refused the update ({code}): {message}"),
        }
    }
}

impl std::error::Error for RpcError {}

impl From<io::Error> for RpcError {
    fn from(error: io::Error) -> Self {
        RpcError::Io(error)
    }
}

fn reply_time_remaining(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        Err(io::ErrorKind::TimedOut.into())
    } else {
        Ok(remaining)
    }
}

pub struct Client {
    pipe: Box<dyn Pipe>,
    nonce: u64,
}

impl Client {
    /// Tries each IPC channel in turn and completes the handshake on the first that answers.
    pub fn connect(connector: &mut dyn Connector, application_id: &str) -> Result<Client, RpcError> {
        let mut failure = RpcError::NotRunning;
        for index in 0..PIPE_COUNT {
            let Ok(pipe) = connector.open(index) else {
                continue;
            };
            let mut client = Client { pipe, nonce: 0 };
            match client.handshake(application_id) {
                Ok(()) => return Ok(client),
                Err(RpcError::InvalidApplicationId) => return Err(RpcError::InvalidApplicationId),
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }

    fn handshake(&mut self, application_id: &str) -> Result<(), RpcError> {
        self.write_frame(OP_HANDSHAKE, &json!({ "v": 1, "client_id": application_id }))?;
        let (op, payload) = self.read_frame(Instant::now() + REPLY_TIMEOUT)?;
        match op {
            OP_FRAME if payload.get("evt").and_then(Value::as_str) == Some("READY") => Ok(()),
            OP_CLOSE if payload.get("code").and_then(Value::as_i64) == Some(4000) => Err(RpcError::InvalidApplicationId),
            OP_CLOSE => Err(RpcError::Protocol("handshake closed")),
            _ => Err(RpcError::Protocol("handshake not acknowledged")),
        }
    }

    fn write_frame(&mut self, op: u32, payload: &Value) -> Result<(), RpcError> {
        let body = serde_json::to_vec(payload).map_err(|_| RpcError::Protocol("unserialisable payload"))?;
        let mut frame = Vec::with_capacity(8 + body.len());
        frame.extend_from_slice(&op.to_le_bytes());
        frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
        frame.extend_from_slice(&body);
        self.pipe.write_all(&frame)?;
        Ok(())
    }

    fn read_frame(&mut self, deadline: Instant) -> Result<(u32, Value), RpcError> {
        let mut header = [0u8; 8];
        self.pipe.read_exact(&mut header, reply_time_remaining(deadline)?)?;
        let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if length > MAX_FRAME_BYTES {
            return Err(RpcError::Protocol("oversized frame"));
        }
        let mut body = vec![0u8; length];
        self.pipe.read_exact(&mut body, reply_time_remaining(deadline)?)?;
        let payload = serde_json::from_slice(&body).unwrap_or(Value::Null);
        Ok((op, payload))
    }

    /// Sets the activity, or clears it when `activity` is `None`.
    pub fn set_activity(&mut self, pid: u32, activity: Option<&Value>) -> Result<(), RpcError> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        let mut args = json!({ "pid": pid });
        if let Some(activity) = activity {
            args["activity"] = activity.clone();
        }
        self.write_frame(OP_FRAME, &json!({ "cmd": "SET_ACTIVITY", "args": args, "nonce": nonce }))?;
        let deadline = Instant::now() + REPLY_TIMEOUT;
        // Unrelated frames may arrive first; skip a bounded number of them.
        for _ in 0..8 {
            let (op, payload) = self.read_frame(deadline)?;
            match op {
                OP_PING => self.write_frame(OP_PONG, &payload)?,
                OP_CLOSE => return Err(RpcError::Io(io::ErrorKind::ConnectionAborted.into())),
                OP_FRAME if payload.get("nonce").and_then(Value::as_str) == Some(nonce.as_str()) => {
                    if payload.get("evt").and_then(Value::as_str) == Some("ERROR") {
                        let data = payload.get("data");
                        return Err(RpcError::Rejected {
                            code: data.and_then(|d| d.get("code")).and_then(Value::as_i64).unwrap_or(0),
                            message: data
                                .and_then(|d| d.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("no message")
                                .chars()
                                .take(120)
                                .collect(),
                        });
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        Err(RpcError::Protocol("no reply to SET_ACTIVITY"))
    }

    pub fn alive(&mut self) -> bool {
        self.pipe.alive()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Discord already shows exactly this.
    Nothing,
    Send,
    /// Rate limited; try again at this time.
    Wait(Instant),
}

/// Suppresses duplicate updates and keeps within Discord's rate limit.
#[derive(Debug, Default)]
pub struct Publisher {
    last: Option<String>,
    sent_at: VecDeque<Instant>,
}

impl Publisher {
    /// `urgent` skips the user-configured spacing but never the hard rate limit.
    pub fn plan(&self, wanted: &str, now: Instant, min_interval: Duration, urgent: bool) -> Plan {
        if self.last.as_deref() == Some(wanted) {
            return Plan::Nothing;
        }
        let mut earliest = now;
        if let Some(last) = self.sent_at.back() {
            if !urgent {
                earliest = earliest.max(*last + min_interval);
            }
        }
        // Keep one slot available for a script, place or activity change.
        let allowance = if urgent { RATE_WINDOW_UPDATES } else { RATE_WINDOW_UPDATES - 1 };
        if self.sent_at.len() >= allowance {
            earliest = earliest.max(self.sent_at[self.sent_at.len() - allowance] + RATE_WINDOW);
        }
        if earliest <= now {
            Plan::Send
        } else {
            Plan::Wait(earliest)
        }
    }

    pub fn record(&mut self, wanted: String, now: Instant) {
        self.last = Some(wanted);
        if self.sent_at.len() >= RATE_WINDOW_UPDATES {
            self.sent_at.pop_front();
        }
        self.sent_at.push_back(now);
    }

    /// Forget what Discord shows (after a reconnect) while keeping the rate history.
    pub fn forget(&mut self) {
        self.last = None;
    }
}

fn soonest(current: Option<Instant>, candidate: Instant) -> Option<Instant> {
    Some(current.map_or(candidate, |c| c.min(candidate)))
}

fn set_status(core: &Core, status: DiscordStatus, error: Option<String>) {
    let changed = {
        let mut state = core.lock();
        let changed = state.rt.discord != status;
        state.rt.discord = status;
        if error.is_some() {
            state.rt.last_error = error;
        }
        changed
    };
    if changed {
        core.notify_ui();
    }
}

/// The Discord worker. Returns after `Core::request_shutdown`, having cleared the presence.
pub fn run(core: Arc<Core>, mut connector: Box<dyn Connector>, application_id: &str, system_idle: fn() -> Option<Duration>) {
    let pid = std::process::id();
    let mut client: Option<Client> = None;
    let mut publisher = Publisher::default();
    let mut backoff = BACKOFF_START;
    let mut next_attempt = Instant::now();
    let mut shown_identity = None;

    loop {
        let now = Instant::now();
        let (resolved, swept, shutdown, interval, urgent, reconnect, auto_connect) = {
            let mut state = core.lock();
            let env = Env { now, unix: unix_now(), foreground: state.rt.foreground.clone(), system_idle: system_idle() };
            let (resolved, swept) = state.resolve(&env);
            let reconnect = std::mem::take(&mut state.rt.reconnect_requested);
            (
                resolved,
                swept,
                state.rt.shutdown,
                Duration::from_secs(match state.config.presence.update_interval_secs {
                    4 => 0,
                    seconds => u64::from(seconds),
                }),
                state.rt.urgent,
                reconnect,
                state.config.general.auto_connect_discord,
            )
        };
        if swept {
            core.notify_ui();
        }
        if shutdown {
            if let Some(client) = client.as_mut() {
                let _ = client.set_activity(pid, None);
            }
            return;
        }
        if reconnect {
            client = None;
            publisher.forget();
            backoff = BACKOFF_START;
            next_attempt = now;
        }

        let (wanted, key, cleared) = match &resolved.desired {
            Desired::Show(activity) => {
                let value = activity.to_json();
                let key = value.to_string();
                (Some(value), key, None)
            }
            Desired::Clear(reason) => (None, String::new(), Some(reason.describe())),
        };
        let mut wake_at = resolved.deadline;
        let identity =
            resolved.view.as_ref().filter(|_| wanted.is_some()).map(|view| (&view.session_id, &view.project, &view.script, &view.activity));
        let urgent = urgent
            || (wanted.is_none() && shown_identity.is_some())
            || identity.is_some_and(|identity| {
                Some(identity) != shown_identity.as_ref().map(|(session, project, script, activity)| (session, project, script, activity))
            });

        if client.is_none() && (reconnect || (wanted.is_some() && auto_connect)) {
            if now >= next_attempt {
                match Client::connect(connector.as_mut(), application_id) {
                    Ok(connected) => {
                        client = Some(connected);
                        publisher.forget();
                        backoff = BACKOFF_START;
                        set_status(&core, DiscordStatus::Connected, None);
                    }
                    Err(error) => {
                        next_attempt = now + backoff;
                        backoff = (backoff * 2).min(BACKOFF_MAX);
                        let status = match &error {
                            RpcError::NotRunning => DiscordStatus::NotRunning,
                            RpcError::InvalidApplicationId => DiscordStatus::InvalidApplicationId,
                            other => DiscordStatus::Error(other.to_string()),
                        };
                        let message = (!matches!(error, RpcError::NotRunning)).then(|| error.to_string());
                        set_status(&core, status, message);
                    }
                }
            }
            if client.is_none() && wanted.is_some() && auto_connect {
                wake_at = soonest(wake_at, next_attempt);
            }
        }

        if let Some(connected) = client.as_mut() {
            if !connected.alive() {
                client = None;
                publisher.forget();
                next_attempt = now;
                set_status(&core, DiscordStatus::NotRunning, None);
                core.lock().rt.published = Published::Nothing;
                continue;
            }
            match publisher.plan(&key, now, interval, urgent) {
                Plan::Nothing => {
                    if urgent {
                        core.lock().rt.urgent = false;
                    }
                }
                Plan::Wait(at) => wake_at = soonest(wake_at, at),
                Plan::Send => match connected.set_activity(pid, wanted.as_ref()) {
                    Ok(()) => {
                        publisher.record(key, now);
                        shown_identity = identity.map(|(session, project, script, activity)| {
                            (session.clone(), project.clone(), script.clone(), activity.clone())
                        });
                        let mut state = core.lock();
                        state.rt.urgent = false;
                        state.rt.last_update_unix = Some(unix_now());
                        state.rt.published = match (&resolved.desired, cleared) {
                            (Desired::Show(activity), _) => Published::Showing(activity.clone()),
                            (_, reason) => Published::Cleared(reason.unwrap_or("")),
                        };
                        drop(state);
                        core.notify_ui();
                    }
                    Err(RpcError::Rejected { code, message }) => {
                        // Sending the same payload again would be refused again.
                        publisher.record(key, now);
                        shown_identity = identity.map(|(session, project, script, activity)| {
                            (session.clone(), project.clone(), script.clone(), activity.clone())
                        });
                        core.log.write(&format!("discord refused update, code {code}"));
                        core.lock().rt.last_error = Some(format!("Discord refused the update ({code}): {message}"));
                        core.notify_ui();
                    }
                    Err(error) => {
                        client = None;
                        publisher.forget();
                        next_attempt = now + backoff;
                        backoff = (backoff * 2).min(BACKOFF_MAX);
                        core.lock().rt.published = Published::Nothing;
                        set_status(&core, DiscordStatus::NotRunning, Some(error.to_string()));
                        continue;
                    }
                },
            }
            if wanted.is_some() {
                // Lets us notice Discord quitting while a presence is on display.
                wake_at = soonest(wake_at, now + LIVENESS_INTERVAL);
            }
        } else if wanted.is_none() {
            let mut state = core.lock();
            if let Some(reason) = cleared {
                if state.rt.published != Published::Cleared(reason) {
                    state.rt.published = Published::Cleared(reason);
                    drop(state);
                    core.notify_ui();
                }
            }
        }

        core.wait(wake_at.map(|at| at.saturating_duration_since(Instant::now())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publisher_suppresses_duplicates() {
        let now = Instant::now();
        let mut publisher = Publisher::default();
        assert_eq!(publisher.plan("a", now, Duration::from_secs(4), false), Plan::Send);
        publisher.record("a".into(), now);
        assert_eq!(publisher.plan("a", now + Duration::from_secs(60), Duration::from_secs(4), false), Plan::Nothing);
        publisher.forget();
        assert_eq!(publisher.plan("a", now + Duration::from_secs(60), Duration::from_secs(4), false), Plan::Send);
    }

    #[test]
    fn a_reply_cannot_start_another_read_after_its_deadline() {
        assert_eq!(reply_time_remaining(Instant::now()).unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn publisher_spaces_updates_and_respects_the_window() {
        let start = Instant::now();
        let gap = Duration::from_secs(4);
        let mut publisher = Publisher::default();
        publisher.record("0".into(), start);
        assert_eq!(publisher.plan("1", start + Duration::from_secs(1), gap, false), Plan::Wait(start + gap));
        assert_eq!(publisher.plan("1", start + Duration::from_secs(1), gap, true), Plan::Send);
        for i in 1..4u64 {
            publisher.record(i.to_string(), start + Duration::from_secs(i));
        }
        assert_eq!(publisher.plan("cursor", start + Duration::from_secs(5), Duration::ZERO, false), Plan::Wait(start + RATE_WINDOW));
        assert_eq!(publisher.plan("script", start + Duration::from_secs(5), Duration::ZERO, true), Plan::Send);
        publisher.record("4".into(), start + Duration::from_secs(4));
        // Five updates in the window: even an urgent one must wait for the oldest to age out.
        assert_eq!(publisher.plan("x", start + Duration::from_secs(5), gap, true), Plan::Wait(start + RATE_WINDOW));
        assert_eq!(publisher.plan("x", start + RATE_WINDOW, gap, true), Plan::Send);
    }
}
