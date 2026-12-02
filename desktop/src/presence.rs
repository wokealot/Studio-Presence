//! Turns the selected session plus settings into the Discord activity.
//!
//! `resolve` is a pure function of its inputs. Privacy is applied while the
//! template fields are built, so nothing downstream can see a hidden value.

use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::brand;
use crate::config::{Config, Extension, IdleBehavior, LargeImage, SmallImage, StatusDisplay, TemplateSlot, TimerMode};
use crate::formatter::{self, Fields};
use crate::privacy::{self, ProjectDecision};
use crate::protocol::{ActivityKind, PlaytestMode, ScriptClass};
use crate::sessions::{Session, SessionTable};

pub const DISCORD_TEXT_MAX: usize = 128;
pub const DISCORD_TEXT_MIN: usize = 2;
pub const BUTTON_LABEL_MAX: usize = 32;
pub const BUTTON_URL_MAX: usize = 512;
pub const MAX_BUTTONS: usize = 2;
const IDLE_RECHECK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Foreground {
    /// No foreground information is being collected.
    #[default]
    Unknown,
    /// Another application has focus.
    Other,
    /// Studio has focus; carries the window title.
    Studio(String),
}

#[derive(Debug, Clone)]
pub struct Env {
    pub now: Instant,
    pub unix: u64,
    pub foreground: Foreground,
    /// Time since the last keyboard or mouse input anywhere in Windows.
    pub system_idle: Option<Duration>,
}

/// Runtime switches that are not part of the saved settings.
#[derive(Debug, Clone, Copy, Default)]
pub struct Switches {
    pub paused: bool,
    pub pause_deadline: Option<Instant>,
    pub sharing_since: u64,
    pub manual_reset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Activity {
    pub details: Option<String>,
    pub state: Option<String>,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    pub small_image: Option<String>,
    pub small_text: Option<String>,
    pub start: Option<u64>,
    pub buttons: Vec<(String, String)>,
    pub status_display: Option<u8>,
}

impl Activity {
    /// The `activity` argument of the RPC `SET_ACTIVITY` command.
    pub fn to_json(&self) -> Value {
        let mut activity = Map::new();
        activity.insert("type".into(), json!(0));
        if let Some(details) = &self.details {
            activity.insert("details".into(), json!(details));
        }
        if let Some(state) = &self.state {
            activity.insert("state".into(), json!(state));
        }
        if let Some(start) = self.start {
            activity.insert("timestamps".into(), json!({ "start": start }));
        }
        let mut assets = Map::new();
        for (key, value) in [
            ("large_image", &self.large_image),
            ("large_text", &self.large_text),
            ("small_image", &self.small_image),
            ("small_text", &self.small_text),
        ] {
            if let Some(value) = value {
                // Image names are sent as links, so Discord fetches them itself.
                if key.ends_with("_image") {
                    assets.insert(key.into(), json!(format!("{}{value}.png", brand::ASSET_BASE_URL)));
                } else {
                    assets.insert(key.into(), json!(value));
                }
            }
        }
        if !assets.is_empty() {
            activity.insert("assets".into(), Value::Object(assets));
        }
        if !self.buttons.is_empty() {
            let buttons: Vec<Value> = self.buttons.iter().map(|(label, url)| json!({ "label": label, "url": url })).collect();
            activity.insert("buttons".into(), Value::Array(buttons));
        }
        if let Some(display) = self.status_display {
            activity.insert("status_display_type".into(), json!(display));
        }
        activity.insert("instance".into(), json!(false));
        Value::Object(activity)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearReason {
    Disabled,
    Paused,
    NoSession,
    NoManualSession,
    HiddenProject,
    Unfocused,
    Idle,
}

impl ClearReason {
    pub fn describe(self) -> &'static str {
        match self {
            ClearReason::Disabled => "Rich Presence is turned off",
            ClearReason::Paused => "Sharing is paused",
            ClearReason::NoSession => "Waiting for Roblox Studio",
            ClearReason::NoManualSession => "Choose a connected Studio window in Sessions",
            ClearReason::HiddenProject => "This project is set to hidden",
            ClearReason::Unfocused => "Hidden while Studio is in the background",
            ClearReason::Idle => "Hidden while idle",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desired {
    Clear(ClearReason),
    Show(Activity),
}

/// Unfiltered facts about the selected session, for the local interface only.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalView {
    pub session_id: String,
    pub project: String,
    pub script: Option<String>,
    pub cursor: Option<String>,
    pub activity: String,
    pub idle: bool,
    /// Unix time the session connected.
    pub started: u64,
}

#[derive(Debug, Clone)]
pub struct Resolved {
    pub desired: Desired,
    /// When the result may change without any new event arriving.
    pub deadline: Option<Instant>,
    pub view: Option<LocalView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Editing,
    Viewing,
    Building,
    Playtesting,
    Simulating,
    CommandBar,
    Studio,
    Idle,
}

fn earliest(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

pub fn resolve(config: &Config, sessions: &SessionTable, switches: &Switches, env: &Env) -> Resolved {
    let timeout = Duration::from_secs(u64::from(config.tuning.session_timeout_secs));
    let mut deadline = sessions.next_expiry(timeout);
    let clear = |reason, deadline, view| Resolved { desired: Desired::Clear(reason), deadline, view };

    let foreground_title = match &env.foreground {
        Foreground::Studio(title) => Some(title.as_str()),
        _ => None,
    };
    let session = sessions.select(config.sessions.mode, foreground_title);
    let (idle, idle_recheck) = match session {
        Some(session) => {
            let focused = foreground_title.is_some_and(|title| sessions.len() == 1 || session.matches_window_title(title));
            idle_state(config, session, env, focused)
        }
        None => (false, None),
    };
    let kind = session.map(|s| detect_kind(config, s, idle));
    let view = session.zip(kind).map(|(s, k)| local_view(config, s, k));

    if !config.enabled || !config.setup_complete {
        return clear(ClearReason::Disabled, deadline, view);
    }
    if switches.paused {
        return clear(ClearReason::Paused, earliest(deadline, switches.pause_deadline), view);
    }
    let (Some(session), Some(kind)) = (session, kind) else {
        let reason = if config.sessions.mode == crate::config::SessionMode::Manual && !sessions.is_empty() {
            ClearReason::NoManualSession
        } else {
            ClearReason::NoSession
        };
        return clear(reason, deadline, view);
    };
    deadline = earliest(deadline, idle_recheck);

    let decision =
        if config.privacy.privacy_mode { ProjectDecision::Private } else { privacy::project_decision(&config.privacy, &session.place) };
    if decision == ProjectDecision::Hide {
        return clear(ClearReason::HiddenProject, deadline, view);
    }
    if config.idle.hide_when_unfocused && env.foreground == Foreground::Other {
        return clear(ClearReason::Unfocused, deadline, view);
    }
    if kind == Kind::Idle && config.idle.behavior == IdleBehavior::Hide {
        return clear(ClearReason::Idle, deadline, view);
    }

    let start = config.visibility.elapsed.then(|| timer_start(config, session, switches));
    let activity = match decision {
        ProjectDecision::Private => private_activity(config, start),
        _ if config.privacy.hide_all_metadata => {
            Activity { large_image: image(config.visibility.large_image, brand::ASSET_APP), start, ..Activity::default() }
        }
        ProjectDecision::Show { alias } => shown_activity(config, session, kind, alias, start),
        ProjectDecision::Hide => return clear(ClearReason::HiddenProject, deadline, view),
    };
    Resolved { desired: Desired::Show(activity), deadline, view }
}

/// Whether the session counts as idle, and when to look again.
fn idle_state(config: &Config, session: &Session, env: &Env, focused: bool) -> (bool, Option<Instant>) {
    if !config.idle.enabled {
        return (false, None);
    }
    let timeout = Duration::from_secs(u64::from(config.idle.timeout_secs));
    if env.now.saturating_duration_since(session.last_active) < timeout {
        return (false, Some(session.last_active + timeout));
    }
    if focused && session.report.kind == ActivityKind::Script && config.idle.behavior == IdleBehavior::ShowIdle {
        return (false, None);
    }
    if !config.idle.use_system_input {
        // A playtest produces no editor events; without input information it is never idle.
        return (session.playtest.is_none(), None);
    }
    if focused {
        if let Some(idle) = env.system_idle.filter(|idle| *idle < timeout) {
            return (false, Some(env.now + (timeout - idle)));
        }
        return (true, Some(env.now + IDLE_RECHECK));
    }
    (true, None)
}

fn detect_kind(config: &Config, session: &Session, idle: bool) -> Kind {
    if idle && config.idle.behavior != IdleBehavior::KeepLast {
        return Kind::Idle;
    }
    if config.visibility.playtest_status {
        match session.playtest {
            Some((PlaytestMode::Play, _)) => return Kind::Playtesting,
            Some((PlaytestMode::Run, _)) => return Kind::Simulating,
            None => {}
        }
    }
    match (session.report.kind, &session.report.script) {
        (ActivityKind::Script, Some(script)) if script.editing => Kind::Editing,
        (ActivityKind::Script, Some(_)) => Kind::Viewing,
        (ActivityKind::CommandBar, _) if config.visibility.command_bar_status => Kind::CommandBar,
        (ActivityKind::Build, _) => Kind::Building,
        _ => Kind::Studio,
    }
}

fn class_noun(class: Option<ScriptClass>) -> &'static str {
    match class {
        Some(ScriptClass::Script) => "a Script",
        Some(ScriptClass::LocalScript) => "a LocalScript",
        Some(ScriptClass::ModuleScript) => "a ModuleScript",
        None => "a script",
    }
}

fn activity_label(kind: Kind, class: Option<ScriptClass>, manual: &str) -> String {
    let manual = manual.trim();
    match kind {
        Kind::Editing => format!("Editing {}", class_noun(class)),
        Kind::Viewing => format!("Viewing {}", class_noun(class)),
        Kind::Building if manual.is_empty() => "Building".into(),
        Kind::Studio if manual.is_empty() => "Working in Studio".into(),
        Kind::Building | Kind::Studio => manual.to_owned(),
        Kind::Playtesting => "Playtesting".into(),
        Kind::Simulating => "Running a simulation".into(),
        Kind::CommandBar => "Using the command bar".into(),
        Kind::Idle => "Idle".into(),
    }
}

fn mode_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Editing => "Editing",
        Kind::Viewing => "Viewing",
        Kind::Building => "Building",
        Kind::Playtesting => "Playtesting",
        Kind::Simulating => "Simulating",
        Kind::CommandBar | Kind::Studio => "Working",
        Kind::Idle => "Idle",
    }
}

fn local_view(config: &Config, session: &Session, kind: Kind) -> LocalView {
    let script = session.report.script.as_ref();
    LocalView {
        session_id: session.id.clone(),
        project: session.display_name().to_owned(),
        script: script.and_then(|s| s.name.clone()),
        cursor: script.and_then(|s| match (s.line, s.column) {
            (Some(line), Some(column)) => Some(format!("{line}:{column}")),
            (Some(line), None) => Some(format!("Line {line}")),
            _ => None,
        }),
        activity: activity_label(kind, script.and_then(|s| s.class), &config.presence.manual_activity),
        idle: kind == Kind::Idle,
        started: session.anchors.session,
    }
}

fn timer_start(config: &Config, session: &Session, switches: &Switches) -> u64 {
    let anchor = match config.timer.mode {
        TimerMode::Session => session.anchors.timer,
        TimerMode::Project => session.anchors.session,
        TimerMode::Script => session.anchors.script,
        TimerMode::Activity => session.anchors.activity,
        TimerMode::Sharing => switches.sharing_since,
    };
    anchor.max(switches.manual_reset)
}

fn image(visible: bool, key: &str) -> Option<String> {
    (visible && !key.is_empty()).then(|| key.to_owned())
}

fn text_field(text: &str, max: usize) -> Option<String> {
    let text = formatter::truncate(text.trim(), max.min(DISCORD_TEXT_MAX));
    (text.chars().count() >= DISCORD_TEXT_MIN).then_some(text)
}

fn private_activity(config: &Config, start: Option<u64>) -> Activity {
    let max = config.presence.max_length as usize;
    let empty = Fields::default();
    let template = &config.templates.private;
    let details = formatter::render(&template.details, &empty);
    let state = formatter::render(&template.state, &empty);
    let large = image(config.visibility.large_image, brand::ASSET_APP);
    let small = image(config.visibility.small_image, brand::ASSET_PRIVATE).filter(|s| Some(s) != large.as_ref());
    Activity {
        details: text_field(if details.is_empty() { "Working in Studio" } else { &details }, max),
        state: text_field(&state, max),
        large_text: large.as_ref().and(text_field(brand::APP_NAME, max)).filter(|_| config.visibility.tooltips),
        small_text: small.as_ref().and(text_field("Private project", max)).filter(|_| config.visibility.tooltips),
        large_image: large,
        small_image: small,
        start,
        buttons: Vec::new(),
        status_display: None,
    }
}

fn shorten_name(name: &str) -> String {
    formatter::truncate(name, 24)
}

fn activity_asset(kind: Kind, class: Option<ScriptClass>) -> &'static str {
    match kind {
        Kind::Editing | Kind::Viewing => class_asset(class),
        Kind::Building => brand::ASSET_BUILDING,
        Kind::Playtesting | Kind::Simulating => brand::ASSET_PLAYTESTING,
        Kind::Idle => brand::ASSET_IDLE,
        Kind::CommandBar | Kind::Studio => brand::ASSET_APP,
    }
}

fn class_asset(class: Option<ScriptClass>) -> &'static str {
    match class {
        Some(ScriptClass::Script) => brand::ASSET_SCRIPT,
        Some(ScriptClass::LocalScript) => brand::ASSET_LOCAL_SCRIPT,
        Some(ScriptClass::ModuleScript) => brand::ASSET_MODULE_SCRIPT,
        None => brand::ASSET_LUAU,
    }
}

fn shown_activity(config: &Config, session: &Session, kind: Kind, alias: Option<String>, start: Option<u64>) -> Activity {
    let vis = &config.visibility;
    let max = config.presence.max_length as usize;
    let scripting = matches!(kind, Kind::Editing | Kind::Viewing);
    let script = session.report.script.as_ref().filter(|_| scripting);
    let excluded = script.is_some_and(|s| privacy::script_excluded(&config.privacy, s.name.as_deref(), s.path.as_deref()));
    let script = script.filter(|_| !excluded);
    let class = script.and_then(|s| s.class).filter(|_| vis.script_class);
    let label = activity_label(kind, class, &config.presence.manual_activity);

    let mut fields = Fields::default();
    let place = &session.place;
    if vis.project {
        fields.set("project", alias.or_else(|| place.project_name.clone()).or_else(|| place.place_name.clone()));
    }
    if vis.place {
        fields.set("place", place.place_name.clone());
    }
    if vis.published_status {
        fields.set("published_status", Some(if place.published() { "Published" } else { "Unpublished" }.into()));
    }
    if vis.activity {
        fields.set("activity", Some(label.clone()));
        fields.set("mode", Some(mode_word(kind).into()));
        if kind == Kind::Building {
            fields.set("container", session.report.container.clone());
        }
    }
    if let Some(script) = script {
        let extension = match config.presence.extension {
            Extension::Luau => ".luau",
            Extension::Lua => ".lua",
            Extension::None => "",
        };
        if vis.script_name {
            if let Some(name) = &script.name {
                let name = if config.presence.short_script_names { shorten_name(name) } else { name.clone() };
                fields.set("script", Some(format!("{name}{extension}")));
                fields.set("script_name", Some(name));
                fields.set("extension", Some(extension.to_owned()));
                if vis.script_path {
                    fields.set("script_path", script.path.clone());
                }
            }
        }
        fields.set("script_type", class.map(|c| c.as_str().to_owned()));
        if vis.language {
            fields.set("language", Some("Luau".into()));
        }
        if vis.line {
            fields.set("line", script.line.map(|v| v.to_string()));
        }
        if vis.column {
            fields.set("column", script.column.map(|v| v.to_string()));
        }
        if vis.total_lines {
            fields.set("total_lines", script.total_lines.map(|v| v.to_string()));
        }
        if vis.line_percentage {
            if let (Some(line), Some(total)) = (script.line, script.total_lines.filter(|t| *t > 0)) {
                let percent = (u64::from(line.min(total)) * 100 / u64::from(total)).min(100);
                fields.set("line_percentage", Some(format!("{percent}%")));
            }
        }
    }

    let script_location = fields.get("script").map(|name| match (fields.get("line"), fields.get("column")) {
        (Some(line), Some(column)) => format!("{name}:{line}:{column}"),
        (Some(line), None) => format!("{name}:{line}"),
        _ => name.to_owned(),
    });
    fields.set("script_location", script_location);

    let slot = match kind {
        Kind::Idle => TemplateSlot::Idle,
        _ if !config.presence.auto_switch_templates => TemplateSlot::Studio,
        Kind::Editing => TemplateSlot::Editing,
        Kind::Viewing => TemplateSlot::Viewing,
        Kind::Building => TemplateSlot::Building,
        Kind::Playtesting | Kind::Simulating => TemplateSlot::Playtesting,
        Kind::CommandBar => TemplateSlot::CommandBar,
        Kind::Studio => TemplateSlot::Studio,
    };
    let template = config.templates.get(slot);
    let manual = !config.presence.manual_activity.trim().is_empty() && matches!(kind, Kind::Building | Kind::Studio);
    let mut details = if manual && vis.activity { label.clone() } else { formatter::render(&template.details, &fields) };
    let mut state = formatter::render(&template.state, &fields);
    if details.is_empty() {
        details = if vis.activity { label.clone() } else { "Working in Studio".into() };
    }
    if state == details {
        state.clear();
    }

    let large_key = match config.presence.large_image {
        LargeImage::App => brand::ASSET_APP,
        LargeImage::Activity => activity_asset(kind, class),
    };
    let large = image(vis.large_image, large_key).or_else(|| image(vis.large_image, brand::ASSET_APP));
    let (small_key, small_tip): (&str, String) = match config.presence.small_image {
        SmallImage::ScriptClass if scripting && class.is_some() => {
            (class_asset(class), class.map(|c| c.as_str()).unwrap_or("Luau").to_owned())
        }
        SmallImage::ScriptClass | SmallImage::Activity => (activity_asset(kind, class), label.clone()),
        SmallImage::Language if scripting && vis.language => (brand::ASSET_LUAU, "Luau".to_owned()),
        SmallImage::Language | SmallImage::None => ("", String::new()),
    };
    let small = image(vis.small_image && vis.activity, small_key).filter(|s| Some(s) != large.as_ref());

    Activity {
        details: text_field(&details, max),
        state: text_field(&state, max),
        large_text: large.as_ref().and(text_field("Roblox Studio", max)).filter(|_| vis.tooltips),
        small_text: small.as_ref().and(text_field(&small_tip, max)).filter(|_| vis.tooltips),
        large_image: large,
        small_image: small,
        start,
        buttons: if vis.buttons { buttons(config, session) } else { Vec::new() },
        status_display: match config.presence.status_display {
            StatusDisplay::Name => None,
            StatusDisplay::State => Some(1),
            StatusDisplay::Details => Some(2),
        },
    }
}

/// Accepts only absolute http(s) URLs Discord will take as a button target.
pub fn valid_button_url(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    url.len() <= BUTTON_URL_MAX
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains('@')
}

fn buttons(config: &Config, session: &Session) -> Vec<(String, String)> {
    let settings = &config.buttons;
    let mut list: Vec<(String, String)> = Vec::new();
    // The experience link is only built for a published place that is being shown by name.
    if settings.experience && session.place.published() && config.visibility.project {
        list.push(("View Experience".into(), format!("https://www.roblox.com/games/{}", session.place.place_id)));
    }
    if settings.profile {
        list.push(("View Developer Profile".into(), settings.profile_url.trim().to_owned()));
    }
    if settings.get_app {
        list.push((format!("Get {}", brand::APP_NAME), brand::REPO_URL.to_owned()));
    }
    if settings.custom {
        list.push((settings.custom_label.trim().to_owned(), settings.custom_url.trim().to_owned()));
    }
    list.retain(|(label, url)| {
        let length = label.chars().count();
        (1..=BUTTON_LABEL_MAX).contains(&length) && valid_button_url(url)
    });
    list.truncate(MAX_BUTTONS);
    list
}

/// Renders the default sample used by the template preview.
pub fn sample_fields() -> Fields {
    let mut fields = Fields::default();
    for (name, value) in [
        ("project", "Anime RPG"),
        ("place", "Anime RPG"),
        ("script", "CombatService.luau"),
        ("script_name", "CombatService"),
        ("script_type", "ModuleScript"),
        ("script_path", "ServerScriptService.Services.CombatService"),
        ("extension", ".luau"),
        ("language", "Luau"),
        ("line", "148"),
        ("column", "24"),
        ("total_lines", "240"),
        ("line_percentage", "61%"),
        ("activity", "Editing a ModuleScript"),
        ("mode", "Editing"),
        ("container", "Workspace"),
        ("published_status", "Published"),
    ] {
        fields.set(name, Some(value.to_owned()));
    }
    fields
}
