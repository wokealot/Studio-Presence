//! User settings: defaults, validation, migration and crash-safe persistence.
//!
//! The file is human-readable JSON in the per-user roaming application data
//! directory. Secrets are never part of it (see `security`).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::brand;

pub const SCHEMA_VERSION: u32 = 1;
pub const CONFIG_FILE: &str = "config.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub schema: u32,
    /// Master switch. Stays off until the user finishes setup and opts in.
    pub enabled: bool,
    pub setup_complete: bool,
    pub visibility: Visibility,
    pub presence: Presence,
    pub templates: Templates,
    pub timer: Timer,
    pub idle: Idle,
    pub privacy: Privacy,
    pub sessions: SessionPrefs,
    pub buttons: Buttons,
    pub general: General,
    pub appearance: Appearance,
    pub tuning: Tuning,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema: SCHEMA_VERSION,
            enabled: false,
            setup_complete: false,
            visibility: Visibility::default(),
            presence: Presence::default(),
            templates: Templates::preset(Preset::VsCode),
            timer: Timer::default(),
            idle: Idle::default(),
            privacy: Privacy::default(),
            sessions: SessionPrefs::default(),
            buttons: Buttons::default(),
            general: General::default(),
            appearance: Appearance::default(),
            tuning: Tuning::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Visibility {
    pub project: bool,
    pub place: bool,
    pub script_name: bool,
    pub script_class: bool,
    pub script_path: bool,
    pub line: bool,
    pub column: bool,
    pub total_lines: bool,
    pub line_percentage: bool,
    pub language: bool,
    pub activity: bool,
    pub published_status: bool,
    pub elapsed: bool,
    pub large_image: bool,
    pub small_image: bool,
    pub tooltips: bool,
    pub buttons: bool,
    pub playtest_status: bool,
    pub command_bar_status: bool,
}

impl Default for Visibility {
    fn default() -> Self {
        Self {
            project: true,
            place: true,
            script_name: true,
            script_class: true,
            script_path: false,
            line: true,
            column: true,
            total_lines: true,
            line_percentage: true,
            language: true,
            activity: true,
            published_status: false,
            elapsed: true,
            large_image: true,
            small_image: true,
            tooltips: true,
            buttons: false,
            playtest_status: true,
            command_bar_status: false,
        }
    }
}

macro_rules! choice_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $label:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub const LABELS: &'static [&'static str] = &[$($label),+];
            pub fn index(self) -> usize {
                Self::ALL.iter().position(|v| *v == self).unwrap_or(0)
            }
            pub fn from_index(index: usize) -> Self {
                Self::ALL[index.min(Self::ALL.len() - 1)]
            }
            pub fn label(self) -> &'static str {
                Self::LABELS[self.index()]
            }
        }
    };
}

choice_enum!(Preset {
    VsCode => "VS Code Style",
    Developer => "Developer",
    Detailed => "Detailed",
    Minimal => "Minimal",
    PrivacyFocused => "Privacy Focused",
    Custom => "Custom",
});

choice_enum!(Extension {
    Luau => ".luau",
    Lua => ".lua",
    None => "No extension",
});

choice_enum!(LargeImage {
    App => "Always the app icon",
    Activity => "Change with activity",
});

choice_enum!(SmallImage {
    ScriptClass => "Script class",
    Language => "Language",
    Activity => "Activity",
    None => "None",
});

choice_enum!(
    /// Which line Discord shows in the compact member-list status.
    StatusDisplay {
        Name => "Application name",
        Details => "Details line",
        State => "State line",
    }
);

choice_enum!(TimerMode {
    Session => "Since Studio connected",
    Project => "Since the project opened",
    Script => "Since the script opened",
    Activity => "Since the activity started",
    Sharing => "Since sharing was enabled",
});

choice_enum!(IdleBehavior {
    ShowIdle => "Show the idle message",
    Hide => "Hide presence",
    KeepLast => "Keep the last activity",
});

choice_enum!(ListMode {
    Blocklist => "Share everything except listed projects",
    Allowlist => "Share only listed projects",
});

choice_enum!(RuleAction {
    Show => "show",
    Private => "private",
    Hide => "hide",
});

choice_enum!(SessionMode {
    MostRecentlyActive => "Most recently active",
    Foreground => "Foreground Studio window",
    MostRecentlyOpened => "Most recently opened",
    Manual => "Chosen manually",
});

choice_enum!(Theme {
    Dark => "Dark",
    Light => "Light",
    System => "Follow Windows",
});

choice_enum!(Accent {
    Blue => "Blue",
    Violet => "Violet",
    Teal => "Teal",
    Green => "Green",
    Amber => "Amber",
    Rose => "Rose",
});

impl Accent {
    /// The accent as 0xRRGGBB.
    pub fn rgb(self) -> u32 {
        match self {
            Accent::Blue => 0x1F7BFF,
            Accent::Violet => 0x8B5CF6,
            Accent::Teal => 0x14B8A6,
            Accent::Green => 0x22A55B,
            Accent::Amber => 0xD98A0B,
            Accent::Rose => 0xE8476B,
        }
    }
}

choice_enum!(Density {
    Comfortable => "Comfortable",
    Compact => "Compact",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Presence {
    pub preset: Preset,
    pub auto_switch_templates: bool,
    pub extension: Extension,
    pub short_script_names: bool,
    pub max_length: u32,
    pub update_interval_secs: u32,
    pub large_image: LargeImage,
    pub small_image: SmallImage,
    pub status_display: StatusDisplay,
    /// Optional label that replaces the detected activity, e.g. "Animating".
    pub manual_activity: String,
}

pub const MANUAL_ACTIVITIES: &[&str] =
    &["Detect automatically", "Animating", "Sculpting terrain", "Designing UI", "Debugging", "Creating VFX", "Modeling"];

impl Default for Presence {
    fn default() -> Self {
        Self {
            preset: Preset::VsCode,
            auto_switch_templates: true,
            extension: Extension::Luau,
            short_script_names: false,
            max_length: 128,
            update_interval_secs: 4,
            large_image: LargeImage::App,
            small_image: SmallImage::ScriptClass,
            status_display: StatusDisplay::Name,
            manual_activity: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Template {
    pub details: String,
    pub state: String,
}

impl Template {
    fn new(details: &str, state: &str) -> Self {
        Self { details: details.to_owned(), state: state.to_owned() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateSlot {
    Editing,
    Viewing,
    Building,
    Playtesting,
    CommandBar,
    Idle,
    Private,
    Studio,
}

impl TemplateSlot {
    pub const ALL: &'static [(TemplateSlot, &'static str)] = &[
        (TemplateSlot::Editing, "Editing a script"),
        (TemplateSlot::Viewing, "Viewing a script"),
        (TemplateSlot::Building, "Building"),
        (TemplateSlot::Playtesting, "Playtesting"),
        (TemplateSlot::CommandBar, "Command bar"),
        (TemplateSlot::Idle, "Idle"),
        (TemplateSlot::Private, "Private project"),
        (TemplateSlot::Studio, "Anything else"),
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Templates {
    pub editing: Template,
    pub viewing: Template,
    pub building: Template,
    pub playtesting: Template,
    pub command_bar: Template,
    pub idle: Template,
    pub private: Template,
    pub studio: Template,
}

impl Default for Templates {
    fn default() -> Self {
        Self::preset(Preset::VsCode)
    }
}

impl Templates {
    pub fn get(&self, slot: TemplateSlot) -> &Template {
        match slot {
            TemplateSlot::Editing => &self.editing,
            TemplateSlot::Viewing => &self.viewing,
            TemplateSlot::Building => &self.building,
            TemplateSlot::Playtesting => &self.playtesting,
            TemplateSlot::CommandBar => &self.command_bar,
            TemplateSlot::Idle => &self.idle,
            TemplateSlot::Private => &self.private,
            TemplateSlot::Studio => &self.studio,
        }
    }

    pub fn get_mut(&mut self, slot: TemplateSlot) -> &mut Template {
        match slot {
            TemplateSlot::Editing => &mut self.editing,
            TemplateSlot::Viewing => &mut self.viewing,
            TemplateSlot::Building => &mut self.building,
            TemplateSlot::Playtesting => &mut self.playtesting,
            TemplateSlot::CommandBar => &mut self.command_bar,
            TemplateSlot::Idle => &mut self.idle,
            TemplateSlot::Private => &mut self.private,
            TemplateSlot::Studio => &mut self.studio,
        }
    }

    /// Built-in template sets. `Custom` returns the VS Code set as a starting point.
    pub fn preset(preset: Preset) -> Self {
        let t = Template::new;
        let idle = t("Idle in Roblox Studio", "");
        let private = t("Working on a private project", "");
        match preset {
            Preset::VsCode | Preset::Custom => Self {
                editing: t("In {project}", "Working on {script_location}"),
                viewing: t("In {project}", "Viewing {script_location}"),
                building: t("Building in {container}", "{project}"),
                playtesting: t("Playtesting {project}", ""),
                command_bar: t("Using the command bar", "{project}"),
                idle,
                private,
                studio: t("Not in a script", "In {project}"),
            },
            Preset::Developer => Self {
                editing: t("Working on {project}", "{script} ({line}/{total_lines})"),
                viewing: t("Working on {project}", "Reading {script}"),
                building: t("Working on {project}", "Building in {container}"),
                playtesting: t("Working on {project}", "Playtesting"),
                command_bar: t("Working on {project}", "Using the command bar"),
                idle,
                private,
                studio: t("Working on {project}", ""),
            },
            Preset::Detailed => Self {
                editing: t("Editing {script}", "{script_type} | Line {line} of {total_lines} | {project}"),
                viewing: t("Viewing {script}", "{script_type} | {total_lines} lines | {project}"),
                building: t("Building in {container}", "{project} | {published_status}"),
                playtesting: t("Playtesting {project}", "{published_status}"),
                command_bar: t("Using the command bar", "{project}"),
                idle,
                private,
                studio: t("Working in Studio", "{project} | {published_status}"),
            },
            Preset::Minimal => Self {
                editing: t("Writing {language}", "{script_type}"),
                viewing: t("Reading {language}", "{script_type}"),
                building: t("Building", ""),
                playtesting: t("Playtesting", ""),
                command_bar: t("Working in Studio", ""),
                idle: t("Idle", ""),
                private: t("Working in Studio", ""),
                studio: t("Working in Studio", ""),
            },
            Preset::PrivacyFocused => Self {
                editing: t("Scripting", ""),
                viewing: t("Scripting", ""),
                building: t("Building", ""),
                playtesting: t("Playtesting", ""),
                command_bar: t("Working in Studio", ""),
                idle: t("Idle", ""),
                private: t("Working in Studio", ""),
                studio: t("Working in Studio", ""),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timer {
    pub mode: TimerMode,
    pub reset_on_script_switch: bool,
    pub reset_on_activity_switch: bool,
    pub reset_after_idle: bool,
}

impl Default for Timer {
    fn default() -> Self {
        Self { mode: TimerMode::Session, reset_on_script_switch: false, reset_on_activity_switch: false, reset_after_idle: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Idle {
    pub enabled: bool,
    pub timeout_secs: u32,
    pub behavior: IdleBehavior,
    /// Treat recent Windows input while Studio is focused as activity.
    pub use_system_input: bool,
    pub hide_when_unfocused: bool,
}

pub const IDLE_TIMEOUT_CHOICES: &[u32] = &[60, 180, 300, 600, 900];

impl Default for Idle {
    fn default() -> Self {
        Self { enabled: true, timeout_secs: 300, behavior: IdleBehavior::ShowIdle, use_system_input: true, hide_when_unfocused: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectRule {
    /// Project or place name with `*`/`?` wildcards, or `id:<place id>`.
    pub pattern: String,
    pub action: RuleAction,
    pub alias: Option<String>,
}

impl Default for ProjectRule {
    fn default() -> Self {
        Self { pattern: String::new(), action: RuleAction::Show, alias: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Privacy {
    pub privacy_mode: bool,
    pub hide_unpublished: bool,
    pub hide_all_metadata: bool,
    pub list_mode: ListMode,
    pub project_rules: Vec<ProjectRule>,
    pub script_exclusions: Vec<String>,
}

impl Default for Privacy {
    fn default() -> Self {
        Self {
            privacy_mode: false,
            hide_unpublished: false,
            hide_all_metadata: false,
            list_mode: ListMode::Blocklist,
            project_rules: Vec::new(),
            script_exclusions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionPrefs {
    pub mode: SessionMode,
}

impl Default for SessionPrefs {
    fn default() -> Self {
        Self { mode: SessionMode::MostRecentlyActive }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Buttons {
    pub experience: bool,
    pub profile: bool,
    pub profile_url: String,
    pub get_app: bool,
    pub custom: bool,
    pub custom_label: String,
    pub custom_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub start_minimized: bool,
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub auto_connect_discord: bool,
    pub port: u16,
    pub notifications: bool,
    pub check_updates_on_start: bool,
    pub auto_install_updates: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            start_minimized: false,
            minimize_to_tray: false,
            close_to_tray: true,
            auto_connect_discord: true,
            port: brand::DEFAULT_PORT,
            notifications: false,
            check_updates_on_start: false,
            auto_install_updates: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: Theme,
    pub accent: Accent,
    pub density: Density,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { theme: Theme::Dark, accent: Accent::Blue, density: Density::Comfortable }
    }
}

/// Internal timing values. Not shown in the interface; editable in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    pub heartbeat_secs: u32,
    pub session_timeout_secs: u32,
    pub cursor_debounce_ms: u32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self { heartbeat_secs: 15, session_timeout_secs: 45, cursor_debounce_ms: 750 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Presence,
    Privacy,
    Appearance,
    General,
}

impl Config {
    /// Forces every value into its supported range. Returns true when something changed.
    pub fn validate(&mut self) -> bool {
        let before = self.clone();
        self.schema = SCHEMA_VERSION;
        if !self.setup_complete {
            self.enabled = false;
        }
        if self.presence.preset == Preset::VsCode {
            let defaults = Templates::preset(Preset::VsCode);
            if self.templates.editing == Template::new("Editing {script}", "{line}:{column} | {project}") {
                self.templates.editing = defaults.editing;
            }
            if self.templates.viewing.details == "Viewing {script}"
                && matches!(self.templates.viewing.state.as_str(), "{project}" | "{line}:{column} | {project}")
            {
                self.templates.viewing = defaults.viewing;
            }
            if self.templates.studio == Template::new("Working in Studio", "{project}") {
                self.templates.studio = defaults.studio;
            }
        }
        self.presence.max_length = self.presence.max_length.clamp(16, 128);
        self.presence.update_interval_secs = self.presence.update_interval_secs.clamp(4, 60);
        truncate_chars(&mut self.presence.manual_activity, 48);
        for (slot, _) in TemplateSlot::ALL {
            let template = self.templates.get_mut(*slot);
            truncate_chars(&mut template.details, 200);
            truncate_chars(&mut template.state, 200);
        }
        self.idle.timeout_secs = self.idle.timeout_secs.clamp(30, 4 * 60 * 60);
        if self.general.port < 1024 || self.general.port == 1194 {
            // Roblox HttpService refuses ports below 1024 and port 1194.
            self.general.port = brand::DEFAULT_PORT;
        }
        self.privacy.project_rules.retain(|r| !r.pattern.trim().is_empty());
        self.privacy.project_rules.truncate(200);
        for rule in &mut self.privacy.project_rules {
            truncate_chars(&mut rule.pattern, 100);
            rule.alias = rule.alias.take().map(|a| a.trim().chars().take(64).collect::<String>()).filter(|a| !a.is_empty());
        }
        self.privacy.script_exclusions.retain(|p| !p.trim().is_empty());
        self.privacy.script_exclusions.truncate(200);
        for pattern in &mut self.privacy.script_exclusions {
            truncate_chars(pattern, 100);
        }
        truncate_chars(&mut self.buttons.profile_url, 512);
        truncate_chars(&mut self.buttons.custom_url, 512);
        truncate_chars(&mut self.buttons.custom_label, 32);
        self.tuning.heartbeat_secs = self.tuning.heartbeat_secs.clamp(5, 60);
        self.tuning.session_timeout_secs = self.tuning.session_timeout_secs.clamp(self.tuning.heartbeat_secs * 2, 600);
        self.tuning.cursor_debounce_ms = self.tuning.cursor_debounce_ms.clamp(250, 5000);
        *self != before
    }

    pub fn reset_section(&mut self, section: Section) {
        let defaults = Config::default();
        match section {
            Section::Presence => {
                self.visibility = defaults.visibility;
                self.presence = defaults.presence;
                self.templates = defaults.templates;
                self.timer = defaults.timer;
                self.buttons = defaults.buttons;
            }
            Section::Privacy => self.privacy = defaults.privacy,
            Section::Appearance => self.appearance = defaults.appearance,
            Section::General => {
                self.general = defaults.general;
                self.idle = defaults.idle;
                self.sessions = defaults.sessions;
            }
        }
    }

    pub fn apply_preset(&mut self, preset: Preset) {
        self.presence.preset = preset;
        if preset != Preset::Custom {
            self.templates = Templates::preset(preset);
        }
        if preset == Preset::PrivacyFocused {
            self.visibility.project = false;
            self.visibility.place = false;
            self.visibility.script_name = false;
            self.visibility.script_path = false;
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| String::from("{}"))
    }

    /// Parses settings text of any known schema version.
    pub fn from_json(text: &str) -> Result<Config, ConfigError> {
        let mut value: Value = serde_json::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;
        if !value.is_object() {
            return Err(ConfigError::Parse(String::from("top level is not an object")));
        }
        migrate(&mut value)?;
        let mut config: Config = serde_json::from_value(value).map_err(|e| ConfigError::Parse(e.to_string()))?;
        config.validate();
        Ok(config)
    }
}

fn truncate_chars(text: &mut String, max: usize) {
    if let Some((index, _)) = text.char_indices().nth(max) {
        text.truncate(index);
    }
}

/// Upgrades a parsed settings document in place to `SCHEMA_VERSION`.
fn migrate(value: &mut Value) -> Result<(), ConfigError> {
    let found = value.get("schema").and_then(Value::as_u64).unwrap_or(0);
    if found > u64::from(SCHEMA_VERSION) {
        return Err(ConfigError::Newer(found));
    }
    let mut version = found as u32;
    while version < SCHEMA_VERSION {
        match version {
            // Pre-release files had no schema field and a flat "port" key.
            0 => {
                if let Some(port) = value.get("port").cloned() {
                    if let Some(object) = value.as_object_mut() {
                        object.remove("port");
                        let general = object.entry("general").or_insert_with(|| Value::Object(Default::default()));
                        if let Some(general) = general.as_object_mut() {
                            general.entry("port").or_insert(port);
                        }
                    }
                }
            }
            _ => return Err(ConfigError::Parse(format!("no migration from schema {version}"))),
        }
        version += 1;
    }
    if let Some(object) = value.as_object_mut() {
        object.insert(String::from("schema"), Value::from(SCHEMA_VERSION));
    }
    Ok(())
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Parse(String),
    /// The file was written by a newer version of the application.
    Newer(u64),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(e) => write!(f, "could not access the settings file: {e}"),
            ConfigError::Parse(e) => write!(f, "the settings file is not valid: {e}"),
            ConfigError::Newer(v) => write!(f, "the settings file uses newer schema {v}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<std::io::Error> for ConfigError {
    fn from(error: std::io::Error) -> Self {
        ConfigError::Io(error)
    }
}

#[derive(Debug, Clone)]
pub struct Paths {
    /// Roaming directory holding `config.json`.
    pub config_dir: PathBuf,
    /// Local directory holding the protected secret and logs.
    pub data_dir: PathBuf,
}

impl Paths {
    pub fn for_current_user() -> Paths {
        // An empty variable counts as unset, so a blank value never yields a relative path.
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let roaming = var("APPDATA").or_else(|| var("XDG_CONFIG_HOME"));
        let local = var("LOCALAPPDATA").or_else(|| var("XDG_DATA_HOME"));
        let fallback = std::env::temp_dir();
        Paths {
            config_dir: roaming.clone().unwrap_or_else(|| fallback.clone()).join(brand::APP_ID),
            data_dir: local.or(roaming).unwrap_or(fallback).join(brand::APP_ID),
        }
    }

    pub fn in_dir(dir: &Path) -> Paths {
        Paths { config_dir: dir.to_path_buf(), data_dir: dir.to_path_buf() }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join(CONFIG_FILE)
    }

    pub fn log_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
}

pub struct Loaded {
    pub config: Config,
    /// Human-readable note when the file had to be recovered or replaced.
    pub note: Option<String>,
}

/// Loads settings, never failing: a missing file yields defaults and a broken
/// file is preserved next to the original before defaults are used.
pub fn load(paths: &Paths) -> Loaded {
    let file = paths.config_file();
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Loaded { config: Config::default(), note: None },
        Err(e) => return Loaded { config: Config::default(), note: Some(ConfigError::Io(e).to_string()) },
    };
    match Config::from_json(&text) {
        Ok(config) => Loaded { config, note: None },
        Err(error) => {
            let backup = paths.config_dir.join(format!("config.invalid-{}.json", unix_now()));
            let kept = fs::rename(&file, &backup).is_ok();
            let note = if kept {
                format!("{error}. Defaults were loaded and the old file was kept as {}.", backup.display())
            } else {
                format!("{error}. Defaults were loaded.")
            };
            Loaded { config: Config::default(), note: Some(note) }
        }
    }
}

/// Writes settings through a temporary file and an atomic rename so a crash or
/// power loss never leaves a half-written file behind.
pub fn save(paths: &Paths, config: &Config) -> Result<(), ConfigError> {
    write_atomic(&paths.config_file(), config.to_json().as_bytes())?;
    Ok(())
}

pub fn write_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = target.with_extension(format!("tmp-{}", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
