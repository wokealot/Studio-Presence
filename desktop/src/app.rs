//! Shared application state and the operations the server, the Discord
//! worker and the interface perform on it.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::config::{self, unix_now, Config, Paths};
use crate::logging::Log;
use crate::presence::{self, Activity, ClearReason, Env, Foreground, LocalView, Resolved, Switches};
use crate::protocol::{Policy, SyncState};
use crate::security::{self, Pairing, RateLimiter};
use crate::sessions::SessionTable;
use crate::updates::UpdateStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pause {
    #[default]
    None,
    Until(Instant),
    Indefinite,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DiscordStatus {
    /// Nothing to publish, so no connection has been attempted.
    #[default]
    Standby,
    Connected,
    NotRunning,
    InvalidApplicationId,
    Error(String),
}

impl DiscordStatus {
    pub fn describe(&self) -> String {
        match self {
            DiscordStatus::Standby => "Standing by".into(),
            DiscordStatus::Connected => "Connected".into(),
            DiscordStatus::NotRunning => "Discord is not running".into(),
            DiscordStatus::InvalidApplicationId => "Discord rejected the application ID".into(),
            DiscordStatus::Error(reason) => format!("Error: {reason}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ServerStatus {
    #[default]
    Stopped,
    Listening(u16),
    Failed(String),
}

impl ServerStatus {
    pub fn describe(&self) -> String {
        match self {
            ServerStatus::Stopped => "Stopped".into(),
            ServerStatus::Listening(port) => format!("Listening on 127.0.0.1:{port}"),
            ServerStatus::Failed(reason) => format!("Not listening: {reason}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Published {
    #[default]
    Nothing,
    Cleared(ClearReasonText),
    Showing(Activity),
}

pub type ClearReasonText = &'static str;

#[derive(Debug, Default)]
pub struct Runtime {
    pub pause: Pause,
    pub sharing_since: u64,
    pub manual_reset: u64,
    pub foreground: Foreground,
    pub discord: DiscordStatus,
    pub server: ServerStatus,
    /// What the Discord worker last sent successfully.
    pub published: Published,
    pub last_update_unix: Option<u64>,
    pub last_error: Option<String>,
    pub plugin_version: Option<String>,
    pub update: UpdateStatus,
    pub notice: Option<String>,
    pub shutdown: bool,
    /// Work the settings window asked for that must run on the tray thread.
    pub pending: Vec<UiCommand>,
    /// Bumped to ask an already open settings window to come to the front.
    pub focus_ui: u32,
    /// Page the settings window should switch to when it is next brought forward.
    pub focus_page: Option<String>,
    /// Latest short message for the settings window, with a counter so repeats show again.
    pub toast: (u32, String),
    pub reconnect_requested: bool,
    /// Set when a change must reach Discord without waiting for the update interval.
    pub urgent: bool,
}

/// Requests from the settings window that need the tray process's main thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    RestartServer,
    ExportSettings,
    ImportSettings,
    CopyDiagnostics,
    CheckUpdates,
    InstallUpdate,
    Exit,
}

pub struct State {
    /// Token the separate settings window authenticates with.
    pub ui_token: Option<String>,
    pub config: Config,
    pub sessions: SessionTable,
    pub pairing: Pairing,
    pub token: Option<String>,
    pub limiter: RateLimiter,
    pub rt: Runtime,
}

impl State {
    pub fn switches(&self, now: Instant) -> Switches {
        let (paused, pause_deadline) = match self.rt.pause {
            Pause::None => (false, None),
            Pause::Until(end) => (now < end, Some(end)),
            Pause::Indefinite => (true, None),
        };
        Switches {
            paused,
            pause_deadline: pause_deadline.filter(|_| paused),
            sharing_since: self.rt.sharing_since,
            manual_reset: self.rt.manual_reset,
        }
    }

    pub fn paused(&self, now: Instant) -> bool {
        self.switches(now).paused
    }

    pub fn policy(&self) -> Policy {
        let vis = &self.config.visibility;
        let open = !self.config.privacy.privacy_mode && !self.config.privacy.hide_all_metadata;
        Policy {
            send_project: open && (vis.project || vis.place),
            send_script_names: open && vis.script_name,
            send_script_paths: open && vis.script_name && (vis.script_path || !self.config.privacy.script_exclusions.is_empty()),
            send_cursor: open && (vis.line || vis.column || vis.line_percentage),
        }
    }

    pub fn sync(&self, now: Instant) -> SyncState {
        SyncState {
            enabled: self.config.enabled,
            privacy_mode: self.config.privacy.privacy_mode,
            setup_complete: self.config.setup_complete,
            paused: self.paused(now),
            discord_connected: self.rt.discord == DiscordStatus::Connected,
            policy: self.policy(),
        }
    }

    /// Expires stale sessions, then computes what should be on Discord right now.
    pub fn resolve(&mut self, env: &Env) -> (Resolved, bool) {
        if let Pause::Until(end) = self.rt.pause {
            if env.now >= end {
                self.rt.pause = Pause::None;
            }
        }
        let timeout = Duration::from_secs(u64::from(self.config.tuning.session_timeout_secs));
        let swept = self.sessions.sweep(env.now, timeout);
        let switches = self.switches(env.now);
        (presence::resolve(&self.config, &self.sessions, &switches, env), swept)
    }

    pub fn local_view(&mut self, now: Instant) -> Option<LocalView> {
        let env = Env { now, unix: unix_now(), foreground: self.rt.foreground.clone(), system_idle: None };
        self.resolve(&env).0.view
    }
}

type Notifier = Box<dyn Fn() + Send + Sync>;

pub struct Core {
    state: Mutex<State>,
    wake: Mutex<bool>,
    wake_signal: Condvar,
    notifier: Mutex<Option<Notifier>>,
    pub paths: Paths,
    pub log: Log,
}

impl Core {
    pub fn new(paths: Paths, config: Config, token: Option<String>) -> Core {
        let now = Instant::now();
        let mut rt = Runtime::default();
        if config.enabled {
            rt.sharing_since = unix_now();
        }
        Core {
            state: Mutex::new(State {
                ui_token: None,
                config,
                sessions: SessionTable::default(),
                pairing: Pairing::default(),
                token,
                limiter: RateLimiter::new(60, 20, now),
                rt,
            }),
            wake: Mutex::new(false),
            wake_signal: Condvar::new(),
            notifier: Mutex::new(None),
            log: Log::new(paths.log_dir()),
            paths,
        }
    }

    /// Loads settings and the pairing token from disk.
    pub fn load(paths: Paths) -> Core {
        let loaded = config::load(&paths);
        let token = security::load_token(&paths);
        let core = Core::new(paths, loaded.config, token);
        if let Some(note) = loaded.note {
            core.log.write("settings file was replaced with defaults");
            core.lock().rt.notice = Some(note);
        }
        core
    }

    /// A panic while holding the lock must not take the whole app down with it.
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_notifier(&self, notifier: Notifier) {
        *self.notifier.lock().unwrap_or_else(|e| e.into_inner()) = Some(notifier);
    }

    /// Tells the interface that something it displays may have changed.
    pub fn notify_ui(&self) {
        if let Some(notifier) = self.notifier.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            notifier();
        }
    }

    /// Wakes the Discord worker.
    pub fn wake_worker(&self) {
        *self.wake.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.wake_signal.notify_one();
    }

    pub fn changed(&self) {
        self.wake_worker();
        self.notify_ui();
    }

    /// Blocks the worker until woken or until `timeout` passes. No timeout means no polling at all.
    pub fn wait(&self, timeout: Option<Duration>) {
        let mut woken = self.wake.lock().unwrap_or_else(|e| e.into_inner());
        if !*woken {
            woken = match timeout {
                Some(timeout) => self.wake_signal.wait_timeout(woken, timeout).unwrap_or_else(|e| e.into_inner()).0,
                None => self.wake_signal.wait(woken).unwrap_or_else(|e| e.into_inner()),
            };
        }
        *woken = false;
    }

    /// Applies a settings change, validates, saves, and pushes it to Discord promptly.
    pub fn update_config(&self, change: impl FnOnce(&mut Config)) {
        let snapshot = {
            let mut state = self.lock();
            let was_enabled = state.config.enabled;
            change(&mut state.config);
            state.config.validate();
            if state.config.enabled && !was_enabled {
                state.rt.sharing_since = unix_now();
            }
            state.rt.urgent = true;
            state.config.clone()
        };
        if let Err(error) = config::save(&self.paths, &snapshot) {
            self.log.write("could not save settings");
            self.lock().rt.last_error = Some(error.to_string());
        }
        self.changed();
    }

    pub fn pause(&self, duration: Option<Duration>) {
        {
            let mut state = self.lock();
            state.rt.pause = match duration {
                Some(duration) => Pause::Until(Instant::now() + duration),
                None => Pause::Indefinite,
            };
            state.rt.urgent = true;
        }
        self.changed();
    }

    pub fn resume(&self) {
        self.lock().rt.pause = Pause::None;
        self.changed();
    }

    pub fn reset_timer(&self) {
        self.lock().rt.manual_reset = unix_now();
        self.changed();
    }

    pub fn begin_pairing(&self) -> Option<String> {
        let code = self.lock().pairing.begin(Instant::now()).ok();
        self.notify_ui();
        code
    }

    /// Forgets the paired plugin and disconnects every session.
    pub fn reset_pairing(&self) {
        {
            let mut state = self.lock();
            state.token = None;
            state.pairing.cancel();
            state.sessions.clear();
            state.rt.urgent = true;
        }
        security::clear_token(&self.paths);
        self.log.write("pairing reset");
        self.changed();
    }

    /// Shows a short message in the settings window.
    pub fn toast(&self, message: &str) {
        let mut state = self.lock();
        state.rt.toast = (state.rt.toast.0.wrapping_add(1), message.to_owned());
    }

    /// Creates the token the settings window uses and stores it, protected, with the port.
    pub fn publish_ui_endpoint(&self, port: u16) {
        // Kept across server restarts so an open settings window stays signed in.
        let existing = self.lock().ui_token.clone();
        let Some(token) = existing.or_else(|| security::random_hex(32).ok()) else {
            return;
        };
        if security::store_ui_endpoint(&self.paths, port, &token).is_err() {
            self.log.write("could not store the settings window token");
        }
        self.lock().ui_token = Some(token);
    }

    pub fn request_reconnect(&self) {
        self.lock().rt.reconnect_requested = true;
        self.changed();
    }

    pub fn request_shutdown(&self) {
        self.lock().rt.shutdown = true;
        self.wake_worker();
    }

    /// Text safe to paste into a bug report: versions and states, no names or secrets.
    pub fn diagnostic_report(&self) -> String {
        let state = self.lock();
        let rt = &state.rt;
        format!(
            "{name} {version}\r\nProtocol: {pmin}-{pmax}\r\nPlugin version: {plugin}\r\nLocal server: {server}\r\nDiscord: {discord}\r\nPaired: {paired}\r\nSessions: {sessions}\r\nSharing enabled: {enabled}\r\nSetup complete: {setup}\r\nPrivacy mode: {privacy}\r\nLast update (unix): {updated}\r\nLast error: {error}\r\n",
            name = crate::brand::APP_NAME,
            version = crate::brand::APP_VERSION,
            pmin = crate::protocol::PROTOCOL_MIN,
            pmax = crate::protocol::PROTOCOL_MAX,
            plugin = rt.plugin_version.as_deref().unwrap_or("unknown"),
            server = rt.server.describe(),
            discord = rt.discord.describe(),
            paired = state.token.is_some(),
            sessions = state.sessions.len(),
            enabled = state.config.enabled,
            setup = state.config.setup_complete,
            privacy = state.config.privacy.privacy_mode,
            updated = rt.last_update_unix.map(|v| v.to_string()).unwrap_or_else(|| "never".into()),
            error = rt.last_error.as_deref().unwrap_or("none"),
        )
    }
}

pub fn describe_clear(reason: ClearReason) -> ClearReasonText {
    reason.describe()
}
