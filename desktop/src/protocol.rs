//! Wire format between the Studio plugin and the companion (protocol v1).
//!
//! Every request body is a JSON object. Unknown fields are rejected so that a
//! typo in either component is caught early; new optional fields are added by
//! raising `PROTOCOL_MAX` and keeping the old version parseable.

use serde::{Deserialize, Serialize};

pub const PROTOCOL_MIN: u32 = 1;
pub const PROTOCOL_MAX: u32 = 1;

pub const MAX_NAME_CHARS: usize = 100;
pub const MAX_PATH_CHARS: usize = 300;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceInfo {
    /// `game.Name` as shown in the Studio title bar.
    #[serde(default)]
    pub place_name: Option<String>,
    /// Published place name when Studio could resolve one.
    #[serde(default)]
    pub project_name: Option<String>,
    #[serde(default)]
    pub place_id: u64,
    #[serde(default)]
    pub game_id: u64,
}

impl PlaceInfo {
    pub fn published(&self) -> bool {
        self.place_id != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Script,
    Build,
    CommandBar,
    #[default]
    Studio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum ScriptClass {
    Script,
    LocalScript,
    ModuleScript,
}

impl ScriptClass {
    pub fn as_str(self) -> &'static str {
        match self {
            ScriptClass::Script => "Script",
            ScriptClass::LocalScript => "LocalScript",
            ScriptClass::ModuleScript => "ModuleScript",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptInfo {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub class: Option<ScriptClass>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub column: Option<u32>,
    #[serde(default)]
    pub total_lines: Option<u32>,
    #[serde(default)]
    pub editing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct ActivityReport {
    #[serde(default)]
    pub kind: ActivityKind,
    #[serde(default)]
    pub script: Option<ScriptInfo>,
    /// Service the user is building in, e.g. "Workspace".
    #[serde(default)]
    pub container: Option<String>,
    /// True when this report was caused by the user doing something.
    #[serde(default)]
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestMode {
    Play,
    Run,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairRequest {
    pub code: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectRequest {
    pub protocol: u32,
    pub plugin_version: String,
    pub place: PlaceInfo,
    #[serde(default)]
    pub activity: ActivityReport,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityRequest {
    pub session_id: String,
    #[serde(default)]
    pub place: Option<PlaceInfo>,
    pub activity: ActivityReport,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionRequest {
    pub session_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaytestRequest {
    /// `None` ends the playtest.
    #[serde(default)]
    pub mode: Option<PlaytestMode>,
    pub place: PlaceInfo,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsRequest {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub privacy_mode: Option<bool>,
}

/// What the plugin is allowed to send. The companion filters again regardless.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Policy {
    pub send_project: bool,
    pub send_script_names: bool,
    pub send_script_paths: bool,
    pub send_cursor: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncState {
    pub enabled: bool,
    pub privacy_mode: bool,
    pub setup_complete: bool,
    pub paused: bool,
    pub discord_connected: bool,
    pub policy: Policy,
}

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub app: &'static str,
    pub version: &'static str,
    pub protocol_min: u32,
    pub protocol_max: u32,
}

#[derive(Debug, Serialize)]
pub struct PairResponse {
    pub token: String,
}

#[derive(Debug, Serialize)]
pub struct ConnectResponse {
    pub session_id: String,
    pub heartbeat_seconds: u32,
    pub cursor_debounce_ms: u32,
    pub sync: SyncState,
}

#[derive(Debug, Serialize)]
pub struct SyncResponse {
    pub sync: SyncState,
}

#[derive(Debug, Serialize)]
pub struct ErrorResponse<'a> {
    pub error: &'a str,
    pub message: &'a str,
}

/// Removes control characters and caps the length of a string received from the plugin.
pub fn clean_text(value: Option<String>, max_chars: usize) -> Option<String> {
    let value = value?;
    let cleaned: String = value.chars().filter(|c| !c.is_control()).take(max_chars).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.len() == cleaned.len() {
        Some(cleaned)
    } else {
        Some(trimmed.to_owned())
    }
}

impl PlaceInfo {
    pub fn sanitized(mut self) -> Self {
        self.place_name = clean_text(self.place_name.take(), MAX_NAME_CHARS);
        self.project_name = clean_text(self.project_name.take(), MAX_NAME_CHARS);
        self
    }
}

impl ActivityReport {
    pub fn sanitized(mut self) -> Self {
        self.container = clean_text(self.container.take(), MAX_NAME_CHARS);
        if let Some(script) = self.script.as_mut() {
            script.name = clean_text(script.name.take(), MAX_NAME_CHARS);
            script.path = clean_text(script.path.take(), MAX_PATH_CHARS);
            script.line = script.line.filter(|v| *v >= 1);
            script.column = script.column.filter(|v| *v >= 1);
        }
        self
    }
}
