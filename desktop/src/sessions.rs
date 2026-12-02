//! One entry per connected Studio window, with independent activity,
//! heartbeat and timer anchors.

use std::time::{Duration, Instant};

use crate::config::{Config, SessionMode};
use crate::protocol::{ActivityReport, PlaceInfo, PlaytestMode};

pub const MAX_SESSIONS: usize = 16;

/// Wall-clock start times (Unix seconds) handed to Discord as timestamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Anchors {
    pub session: u64,
    pub script: u64,
    pub activity: u64,
    /// Start of the "session" timer; moves when a reset option fires.
    pub timer: u64,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub place: PlaceInfo,
    pub plugin_version: String,
    pub opened_order: u64,
    pub last_seen: Instant,
    pub last_active: Instant,
    pub report: ActivityReport,
    pub playtest: Option<(PlaytestMode, Instant)>,
    pub anchors: Anchors,
    pub ignored: bool,
    window_confirmed: bool,
}

impl Session {
    fn deadline(&self, timeout: Duration) -> Instant {
        // Studio may delay requests from a background window for more than a minute.
        let timeout = if self.window_confirmed { timeout.max(Duration::from_secs(180)) } else { timeout };
        self.last_seen + timeout
    }

    pub(crate) fn matching_window(&self, titles: &[String]) -> Option<usize> {
        titles.iter().position(|title| self.matches_window_title(title))
    }

    pub(crate) fn matches_window_title(&self, title: &str) -> bool {
        let title = title.strip_suffix(" - Roblox Studio").unwrap_or(title);
        [self.place.place_name.as_deref(), self.place.project_name.as_deref()].into_iter().flatten().any(|name| {
            let name = name.trim();
            !name.is_empty() && (title.eq_ignore_ascii_case(name) || title.split(" - ").any(|part| part.trim().eq_ignore_ascii_case(name)))
        })
    }

    fn script_key(report: &ActivityReport) -> Option<(&Option<String>, &Option<String>)> {
        report.script.as_ref().map(|s| (&s.path, &s.name))
    }

    /// Applies a report from the plugin and moves timer anchors as configured.
    pub fn apply_report(&mut self, report: ActivityReport, now: Instant, unix: u64, config: &Config) {
        self.last_seen = now;
        let idle_for = now.saturating_duration_since(self.last_active);
        let was_idle = config.idle.enabled && idle_for >= Duration::from_secs(u64::from(config.idle.timeout_secs));
        if report.active {
            self.last_active = now;
            if was_idle && config.timer.reset_after_idle {
                self.anchors.timer = unix;
                self.anchors.activity = unix;
            }
        }
        if Self::script_key(&report) != Self::script_key(&self.report) {
            self.anchors.script = unix;
            if config.timer.reset_on_script_switch {
                self.anchors.timer = unix;
            }
        }
        if report.kind != self.report.kind {
            self.mark_activity_switch(unix, config);
        }
        self.report = report;
    }

    fn mark_activity_switch(&mut self, unix: u64, config: &Config) {
        self.anchors.activity = unix;
        if config.timer.reset_on_activity_switch {
            self.anchors.timer = unix;
        }
    }

    pub fn display_name(&self) -> &str {
        self.place.project_name.as_deref().or(self.place.place_name.as_deref()).unwrap_or("Untitled place")
    }
}

#[derive(Debug, Default)]
pub struct SessionTable {
    list: Vec<Session>,
    next_order: u64,
    /// Session picked by the user for `SessionMode::Manual`.
    pub manual: Option<String>,
}

impl SessionTable {
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Session> {
        self.list.iter()
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.list.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Session> {
        self.list.iter_mut().find(|s| s.id == id)
    }

    /// Registers a session. When the table is full the stalest session is replaced.
    pub fn connect(
        &mut self,
        id: String,
        place: PlaceInfo,
        plugin_version: String,
        report: ActivityReport,
        now: Instant,
        unix: u64,
    ) -> &Session {
        if self.list.len() >= MAX_SESSIONS {
            if let Some(index) = (0..self.list.len()).min_by_key(|i| self.list[*i].last_seen) {
                self.list.swap_remove(index);
            }
        }
        self.next_order += 1;
        self.list.push(Session {
            id,
            place,
            plugin_version,
            opened_order: self.next_order,
            last_seen: now,
            last_active: now,
            report,
            playtest: None,
            anchors: Anchors { session: unix, script: unix, activity: unix, timer: unix },
            ignored: false,
            window_confirmed: false,
        });
        &self.list[self.list.len() - 1]
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|s| s.id != id);
        if self.manual.as_deref() == Some(id) {
            self.manual = None;
        }
        before != self.list.len()
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.manual = None;
    }

    pub fn confirm_open_windows(&mut self, mut titles: Vec<String>) -> bool {
        let mut changed = false;
        for session in &mut self.list {
            let matched = session.matching_window(&titles);
            if let Some(index) = matched {
                titles.remove(index);
            }
            changed |= session.window_confirmed != matched.is_some();
            session.window_confirmed = matched.is_some();
        }
        changed
    }

    /// Drops sessions and playtests whose heartbeat is overdue. Returns true on change.
    pub fn sweep(&mut self, now: Instant, timeout: Duration) -> bool {
        let before = self.list.len();
        self.list.retain(|session| now < session.deadline(timeout));
        let mut changed = before != self.list.len();
        for session in &mut self.list {
            if let Some((_, seen)) = session.playtest {
                if now.saturating_duration_since(seen) >= timeout {
                    session.playtest = None;
                    changed = true;
                }
            }
        }
        if let Some(manual) = &self.manual {
            if !self.list.iter().any(|s| &s.id == manual) {
                self.manual = None;
            }
        }
        changed
    }

    /// Earliest moment at which `sweep` could remove something.
    pub fn next_expiry(&self, timeout: Duration) -> Option<Instant> {
        self.list.iter().flat_map(|s| [Some(s.deadline(timeout)), s.playtest.map(|(_, seen)| seen + timeout)]).flatten().min()
    }

    /// Records a playtest reported from a play-mode data model. Studio does not
    /// expose which window a play session belongs to, so it is matched by place.
    pub fn set_playtest(&mut self, place: &PlaceInfo, mode: Option<PlaytestMode>, now: Instant, unix: u64, config: &Config) -> bool {
        let matches = |s: &Session| {
            if place.place_id != 0 {
                s.place.place_id == place.place_id
            } else {
                s.place.place_id == 0 && s.place.place_name == place.place_name
            }
        };
        let Some(session) = self.list.iter_mut().filter(|s| matches(s)).max_by_key(|s| s.last_active) else {
            return false;
        };
        let was = session.playtest.map(|(m, _)| m);
        session.playtest = mode.map(|m| (m, now));
        if mode.is_some() {
            session.last_active = now;
        }
        if was != mode {
            session.mark_activity_switch(unix, config);
        }
        true
    }

    fn most_recently_active(&self) -> Option<&Session> {
        self.list.iter().filter(|s| !s.ignored).max_by_key(|s| s.last_active)
    }

    /// Picks the session whose activity is published.
    ///
    /// `foreground_title` is the title of the focused window when it belongs to Studio.
    pub fn select(&self, mode: SessionMode, foreground_title: Option<&str>) -> Option<&Session> {
        let eligible = || self.list.iter().filter(|s| !s.ignored);
        match mode {
            SessionMode::MostRecentlyActive => self.most_recently_active(),
            SessionMode::MostRecentlyOpened => eligible().max_by_key(|s| s.opened_order),
            SessionMode::Manual => self.manual.as_deref().and_then(|id| eligible().find(|s| s.id == id)),
            SessionMode::Foreground => {
                let by_title = foreground_title.and_then(|title| {
                    let mut hits =
                        eligible().filter(|s| s.place.place_name.as_deref().is_some_and(|name| !name.is_empty() && title.contains(name)));
                    match (hits.next(), hits.next()) {
                        (Some(only), None) => Some(only),
                        _ => None,
                    }
                });
                by_title.or_else(|| self.most_recently_active())
            }
        }
    }
}
