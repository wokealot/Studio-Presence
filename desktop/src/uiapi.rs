//! The API the separate settings window uses (`/ui/v1/*`).
//!
//! The window is its own process so that closing it frees everything it
//! used. It reads one JSON snapshot of state and sends back either a whole
//! new settings document or a named action. It authenticates with a token
//! that is regenerated every start and stored protected for this user.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::app::{Core, DiscordStatus, Published, ServerStatus, State, UiCommand};
use crate::brand;
use crate::config::{unix_now, Config, Preset, Section};
use crate::platform;
use crate::presence::{ClearReason, Desired, Env};
use crate::updates::{self, UpdateStatus};

const GOOD: u8 = 1;
const WARN: u8 = 2;
const BAD: u8 = 3;
const MUTED: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharingStatus {
    Off,
    Paused,
    WaitingForStudio,
    ChooseStudioWindow,
    Hidden(ClearReason),
    WaitingForDiscord,
    ConnectingToDiscord,
    UpdatingDiscord,
    Sharing,
    Error,
}

impl SharingStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Rich Presence is off",
            Self::Paused => "Sharing is paused",
            Self::WaitingForStudio => "Waiting for Roblox Studio",
            Self::ChooseStudioWindow => "Choose a Studio window",
            Self::Hidden(reason) => reason.describe(),
            Self::WaitingForDiscord => "Waiting for Discord",
            Self::ConnectingToDiscord => "Connecting to Discord",
            Self::UpdatingDiscord => "Updating Discord",
            Self::Sharing => "Sharing your Studio activity",
            Self::Error => "Needs attention",
        }
    }

    pub fn tone(self) -> u8 {
        match self {
            Self::Sharing => GOOD,
            Self::Paused | Self::ChooseStudioWindow | Self::WaitingForDiscord => WARN,
            Self::Error => BAD,
            _ => MUTED,
        }
    }
}

pub fn sharing_status(state: &State, desired: &Desired) -> SharingStatus {
    if matches!(state.rt.server, ServerStatus::Failed(_)) {
        return SharingStatus::Error;
    }
    match desired {
        Desired::Clear(ClearReason::Disabled) => SharingStatus::Off,
        Desired::Clear(ClearReason::Paused) => SharingStatus::Paused,
        Desired::Clear(ClearReason::NoSession) => SharingStatus::WaitingForStudio,
        Desired::Clear(ClearReason::NoManualSession) => SharingStatus::ChooseStudioWindow,
        Desired::Clear(reason) => SharingStatus::Hidden(*reason),
        Desired::Show(_) => match state.rt.discord {
            DiscordStatus::Connected if matches!(state.rt.published, Published::Showing(_)) => SharingStatus::Sharing,
            DiscordStatus::Connected => SharingStatus::UpdatingDiscord,
            DiscordStatus::Standby => SharingStatus::ConnectingToDiscord,
            DiscordStatus::NotRunning => SharingStatus::WaitingForDiscord,
            DiscordStatus::InvalidApplicationId | DiscordStatus::Error(_) => SharingStatus::Error,
        },
    }
}

/// Everything the settings window shows, in one document.
pub fn state(core: &Core) -> Value {
    state_with_windows(core, platform::studio_window_titles())
}

fn state_with_windows(core: &Core, studio_windows: Vec<String>) -> Value {
    let startup = platform::startup_enabled();
    let discord_running = platform::discord_available();
    let plugin_installed = platform::studio_plugins_dir()
        .is_some_and(|dir| dir.join(brand::PLUGIN_FILE_NAME).exists() || dir.join(brand::LEGACY_PLUGIN_FILE_NAME).exists());
    let stats = platform::process_stats();
    let mut state = core.lock();
    let now = Instant::now();
    let env = Env { now, unix: unix_now(), foreground: state.rt.foreground.clone(), system_idle: platform::system_idle() };
    let resolved = state.resolve(&env).0;
    let paused = state.paused(now);
    let pairing = state.pairing.current(now).map(|(code, left)| json!({ "code": code, "seconds": left.as_secs() }));
    let paired = state.token.is_some();
    let sessions_connected = state.sessions.len();
    let config = &state.config;
    let rt = &state.rt;

    let (preview, live) = match &resolved.desired {
        Desired::Show(activity) => (
            json!({
                "live": true,
                "details": activity.details,
                "state": activity.state,
                "start": activity.start,
                "buttons": activity.buttons.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>(),
                "small_image": activity.small_image.is_some(),
            }),
            true,
        ),
        Desired::Clear(reason) => {
            (json!({ "live": false, "note": format!("Nothing is shown on Discord right now. {}.", reason.describe()) }), false)
        }
    };
    let showing = live && matches!(rt.published, Published::Showing(_));
    let hero = if !config.setup_complete {
        ("Setup is not finished", "Open Setup to choose what to share. Nothing is shared until you do.".to_owned(), false)
    } else if !config.enabled {
        ("Rich Presence is off", "Nothing is being shared.".to_owned(), false)
    } else if paused {
        ("Sharing is paused", "Your presence is hidden until you resume.".to_owned(), false)
    } else if showing {
        ("Rich Presence is enabled", "Your Roblox Studio activity is being shown on Discord.".to_owned(), true)
    } else if !paired {
        ("Waiting for Studio", "Install the bundled plugin from Setup or About, then restart Roblox Studio.".to_owned(), true)
    } else if sessions_connected > 0 && rt.discord == DiscordStatus::NotRunning && live {
        ("Waiting for Discord", "Start the Discord desktop app and your presence will appear.".to_owned(), true)
    } else if rt.discord == DiscordStatus::InvalidApplicationId && live {
        ("Discord rejected this build", "The Discord application ID in this build is not valid.".to_owned(), false)
    } else {
        let detail = match &resolved.desired {
            Desired::Clear(reason) => format!("{}.", reason.describe()),
            Desired::Show(_) => "Connecting to Discord.".to_owned(),
        };
        ("Rich Presence is enabled", detail, true)
    };
    let discord = match (&rt.discord, discord_running) {
        (DiscordStatus::Connected, _) => ("Connected".to_owned(), GOOD),
        (DiscordStatus::Standby, true) => ("Running, standing by".to_owned(), MUTED),
        (DiscordStatus::Standby, false) | (DiscordStatus::NotRunning, _) => ("Not running".to_owned(), WARN),
        (other, _) => (other.describe(), BAD),
    };
    let studio = match (paired, sessions_connected) {
        (false, _) => ("Waiting for the plugin".to_owned(), WARN),
        (true, 0) => ("Waiting for Studio".to_owned(), MUTED),
        (true, 1) => ("Connected".to_owned(), GOOD),
        (true, count) => (format!("{count} windows connected"), GOOD),
    };
    let pill = if !config.enabled {
        ("Off", MUTED)
    } else if paused {
        ("Paused", WARN)
    } else if showing {
        ("Live", GOOD)
    } else {
        ("Waiting", MUTED)
    };
    let status = sharing_status(&state, &resolved.desired);
    let selected = resolved.view.as_ref().map(|v| v.session_id.clone());
    let mut sessions: Vec<Value> = state
        .sessions
        .iter()
        .map(|s| {
            let what = match (&s.playtest, &s.report.script) {
                (Some(_), _) => "Playtesting".to_owned(),
                (None, Some(script)) => format!("Script: {}", script.name.as_deref().unwrap_or("unnamed")),
                (None, None) => "In Studio".to_owned(),
            };
            json!({ "id": s.id, "name": s.display_name(), "what": what, "selected": selected.as_deref() == Some(s.id.as_str()), "ignored": s.ignored, "connected": true })
        })
        .collect();
    let mut unmatched_windows = studio_windows;
    for session in state.sessions.iter() {
        if let Some(index) = session.matching_window(&unmatched_windows) {
            unmatched_windows.remove(index);
        }
    }
    sessions.extend(unmatched_windows.into_iter().map(|title| {
        let name = title.strip_suffix(" - Roblox Studio").unwrap_or(&title);
        json!({ "name": name, "what": "Waiting for the Studio plugin", "connected": false })
    }));

    let pause_index = match rt.pause {
        crate::app::Pause::Until(end) if end > now => {
            if end.saturating_duration_since(now) > Duration::from_secs(15 * 60) {
                2
            } else {
                1
            }
        }
        crate::app::Pause::Indefinite => 3,
        _ => 0,
    };
    json!({
        "version": brand::APP_VERSION,
        "config": config,
        "focus": rt.focus_ui,
        "focus_page": rt.focus_page,
        "toast": { "seq": rt.toast.0, "text": rt.toast.1 },
        "hero": { "title": hero.0, "detail": hero.1, "active": hero.2 },
        "discord": { "text": discord.0, "tone": discord.1, "running": discord_running },
        "studio": { "text": studio.0, "tone": studio.1 },
        "pill": { "text": pill.0, "tone": pill.1 },
        "status": { "text": status.label(), "tone": status.tone() },
        "sessions": sessions,
        "paired": paired,
        "pairing": pairing,
        "pause": pause_index,
        "preview": preview,
        "view": resolved.view.as_ref().map(|v| json!({ "project": v.project, "script": v.script, "cursor": v.cursor, "activity": v.activity, "started": v.started })),
        "startup": startup,
        "system_light": platform::system_uses_light_theme(),
        "plugin_installed": plugin_installed,
        "plugin_bundled": !brand::PLUGIN_FILE.is_empty(),
        "plugin_version": rt.plugin_version,
        "server": rt.server.describe(),
        "server_ok": matches!(rt.server, crate::app::ServerStatus::Listening(_)),
        "last_error": rt.last_error,
        "last_update": rt.last_update_unix,
        "update": rt.update.describe(),
        "update_available": matches!(rt.update, UpdateStatus::Available(_)),
        "update_install_supported": updates::can_install(),
        "notice": rt.notice,
        "memory": stats.map(|s| json!({ "private_mb": s.private_bytes as f64 / 1048576.0, "working_set_mb": s.working_set_bytes as f64 / 1048576.0 })),
    })
}

/// Replaces the settings with a document sent by the window. Sharing can only be
/// switched on here once setup is complete, exactly as everywhere else.
pub fn set_config(core: &Core, value: Value) -> Result<(), String> {
    let text = value.to_string();
    let mut new = Config::from_json(&text).map_err(|e| e.to_string())?;
    new.enabled &= new.setup_complete;
    core.update_config(|config| *config = new);
    Ok(())
}

fn check_updates(core: &Core) {
    {
        let mut state = core.lock();
        if matches!(state.rt.update, UpdateStatus::Checking | UpdateStatus::Installing(_)) {
            return;
        }
        state.rt.update = UpdateStatus::Checking;
    }
    let status = match platform::https_get("api.github.com", &updates::release_api_path()) {
        Ok(body) => updates::status_from_release_json(&body),
        Err(error) => UpdateStatus::Failed(error.to_string()),
    };
    let automatic = {
        let mut state = core.lock();
        state.rt.update = status;
        state.config.general.auto_install_updates
    };
    core.notify_ui();
    if automatic {
        install_update(core);
    }
}

/// Checks GitHub for a newer release on a short-lived thread.
pub fn check_updates_in_background(core: &Arc<Core>) {
    let core = Arc::clone(core);
    let _ = std::thread::Builder::new().name("update-check".into()).stack_size(128 * 1024).spawn(move || check_updates(&core));
}

fn install_update(core: &Core) {
    if !updates::can_install() {
        return;
    }
    let version = {
        let mut state = core.lock();
        let UpdateStatus::Available(version) = &state.rt.update else { return };
        let version = version.clone();
        state.rt.update = UpdateStatus::Installing(version.clone());
        version
    };
    core.notify_ui();
    if updates::install(&version).is_err() {
        core.lock().rt.update = UpdateStatus::InstallFailed(version);
        core.notify_ui();
    }
}

pub fn install_update_in_background(core: &Arc<Core>) {
    let core = Arc::clone(core);
    let _ = std::thread::Builder::new().name("update-install".into()).spawn(move || install_update(&core));
}

pub fn install_plugin(core: &Core) -> bool {
    if brand::PLUGIN_FILE.is_empty() {
        core.toast("This build does not include the Studio plugin.");
        return false;
    }
    let Some(folder) = platform::studio_plugins_dir() else {
        core.toast("Could not find the Roblox Studio plugins folder.");
        return false;
    };
    let written = (|| -> std::io::Result<()> {
        use std::io::{Error, ErrorKind};

        let template = std::str::from_utf8(brand::PLUGIN_FILE).map_err(|error| Error::new(ErrorKind::InvalidData, error))?;
        if !template.contains("STUDIO_PRESENCE_INSTALL_TOKEN") || !template.contains("STUDIO_PRESENCE_INSTALL_PORT") {
            return Err(Error::new(ErrorKind::InvalidData, "Invalid plugin template"));
        }
        let mut state = core.lock();
        let token = match &state.token {
            Some(token) => token.clone(),
            None => {
                let token = crate::security::random_hex(32)?;
                crate::security::store_token(&core.paths, &token)?;
                state.token = Some(token.clone());
                token
            }
        };
        let plugin = template
            .replace("STUDIO_PRESENCE_INSTALL_TOKEN", &token)
            .replace("STUDIO_PRESENCE_INSTALL_PORT", &state.config.general.port.to_string());
        std::fs::create_dir_all(&folder)?;
        crate::config::write_atomic(&folder.join(brand::PLUGIN_FILE_NAME), plugin.as_bytes())?;
        match std::fs::remove_file(folder.join(brand::LEGACY_PLUGIN_FILE_NAME)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    })();
    core.toast(match written {
        Ok(()) => "Plugin installed. Restart Roblox Studio to load it.",
        Err(_) => "Could not write the plugin file.",
    });
    written.is_ok()
}

/// Runs a named action from the settings window.
pub fn action(core: &Core, request: &Value) -> Result<(), String> {
    let name = request.get("action").and_then(Value::as_str).ok_or("missing action")?;
    let text = |key: &str| request.get(key).and_then(Value::as_str).map(str::to_owned);
    let flag = |key: &str| request.get(key).and_then(Value::as_bool).unwrap_or(false);
    let number = |key: &str| request.get(key).and_then(Value::as_u64).unwrap_or(0);
    let queue = |command: UiCommand| {
        core.lock().rt.pending.push(command);
        core.notify_ui();
    };
    match name {
        "pair" => {
            core.begin_pairing();
        }
        "pause" => match number("seconds") {
            0 => core.pause(None),
            seconds => core.pause(Some(Duration::from_secs(seconds.min(24 * 3600)))),
        },
        "resume" => core.resume(),
        "reset_timer" => {
            core.reset_timer();
            core.toast("Timer reset.");
        }
        "reconnect" => core.request_reconnect(),
        "reset_pairing" => {
            core.reset_pairing();
            core.toast("Pairing reset.");
        }
        "check_updates" => queue(UiCommand::CheckUpdates),
        "install_update" => queue(UiCommand::InstallUpdate),
        "exit" => queue(UiCommand::Exit),
        "install_plugin" => {
            install_plugin(core);
        }
        "startup" => {
            if platform::set_startup(flag("on")).is_err() {
                core.toast("Windows did not allow the startup entry to be changed.");
            }
            core.notify_ui();
        }
        "select_session" => {
            let id = text("id").ok_or("missing id")?;
            {
                let mut state = core.lock();
                if !state.sessions.get(&id).is_some_and(|session| !session.ignored) {
                    return Err("This Studio window is no longer available.".into());
                }
                state.sessions.manual = Some(id);
            }
            core.update_config(|c| c.sessions.mode = crate::config::SessionMode::Manual);
        }
        "ignore_session" => {
            let id = text("id").ok_or("missing id")?;
            if let Some(session) = core.lock().sessions.get_mut(&id) {
                session.ignored = flag("on");
            }
            core.changed();
        }
        "preset" => core.update_config(|c| c.apply_preset(Preset::from_index(number("index") as usize))),
        "reset_section" => {
            let section = match text("name").as_deref() {
                Some("presence") => Section::Presence,
                Some("privacy") => Section::Privacy,
                Some("appearance") => Section::Appearance,
                Some("general") => Section::General,
                _ => return Err("unknown section".into()),
            };
            core.update_config(|c| c.reset_section(section));
            if section == Section::General {
                queue(UiCommand::RestartServer);
            }
            core.toast("Section reset.");
        }
        "reset_all" => {
            core.update_config(|c| {
                let setup = c.setup_complete;
                *c = Config::default();
                c.setup_complete = setup;
            });
            core.toast("All settings reset. Sharing is off until you enable it.");
            queue(UiCommand::RestartServer);
        }
        "complete_setup" => core.update_config(|c| {
            c.setup_complete = true;
            c.enabled = true;
        }),
        "open" => match text("what").as_deref() {
            Some("logs") => {
                let folder = core.paths.log_dir();
                let _ = std::fs::create_dir_all(&folder);
                platform::open_external(&folder.display().to_string());
            }
            Some("repo") => platform::open_external(brand::REPO_URL),
            Some("releases") => platform::open_external(brand::RELEASES_URL),
            Some("issues") => platform::open_external(brand::ISSUES_URL),
            _ => return Err("unknown target".into()),
        },
        "restart_server" => queue(UiCommand::RestartServer),
        "export" => queue(UiCommand::ExportSettings),
        "import" => queue(UiCommand::ImportSettings),
        "copy_report" => queue(UiCommand::CopyDiagnostics),
        _ => return Err(format!("unknown action {name}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connected_discord_does_not_hide_a_missing_manual_selection() {
        let mut config = Config { enabled: true, setup_complete: true, ..Config::default() };
        config.sessions.mode = crate::config::SessionMode::Manual;
        let core = Core::new(crate::config::Paths::in_dir(&std::env::temp_dir()), config, Some("paired".into()));
        let now = Instant::now();
        {
            let mut state = core.lock();
            state.rt.discord = DiscordStatus::Connected;
            state.sessions.connect("first".into(), Default::default(), "0.2.4".into(), Default::default(), now, unix_now());
        }
        let waiting = state_with_windows(&core, Vec::new());
        assert_eq!(waiting["discord"]["text"], "Connected");
        assert_eq!(waiting["status"]["text"], "Choose a Studio window");

        core.lock().sessions.manual = Some("first".into());
        let updating = state_with_windows(&core, Vec::new());
        assert_eq!(updating["status"]["text"], "Updating Discord");
        assert_eq!(updating["pill"]["text"], "Waiting");
    }

    #[test]
    fn lists_open_windows_even_before_the_plugin_connects() {
        let core = Core::new(crate::config::Paths::in_dir(&std::env::temp_dir()), Config::default(), None);
        let now = Instant::now();
        core.lock().sessions.connect(
            "first".into(),
            crate::protocol::PlaceInfo { place_name: Some("Arena".into()), ..Default::default() },
            "0.2.3".into(),
            Default::default(),
            now,
            unix_now(),
        );
        let titles = ["Arena - Roblox Studio", "Other - Roblox Studio", "Third - Roblox Studio"];
        let state = state_with_windows(&core, titles.into_iter().map(str::to_owned).collect());
        let sessions = state["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 3);
        assert_eq!(sessions[0]["id"], "first");
        assert_eq!(sessions[0]["connected"], true);
        assert_eq!(sessions[1]["name"], "Other");
        assert_eq!(sessions[2]["name"], "Third");
        assert_eq!(sessions[2]["connected"], false);
    }
}
