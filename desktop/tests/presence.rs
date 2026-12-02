#![allow(clippy::field_reassign_with_default)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use serde_json::json;
use studio_presence::app::Core;
use studio_presence::config::unix_now;
use studio_presence::config::*;
use studio_presence::presence::{Activity, ClearReason, Desired, Env, Foreground};
use studio_presence::privacy::parse_project_rules;

fn env_at(now: Instant) -> Env {
    Env { now, unix: unix_now(), foreground: Foreground::Unknown, system_idle: None }
}

fn desired(core: &Core) -> Desired {
    core.lock().resolve(&env_at(Instant::now())).0.desired
}

fn shown(core: &Core) -> Activity {
    match desired(core) {
        Desired::Show(activity) => activity,
        Desired::Clear(reason) => panic!("expected a presence, got clear: {reason:?}"),
    }
}

fn editing_core(tag: &str, config: Config) -> (std::sync::Arc<Core>, String, String) {
    let core = core_with(config, tag);
    let token = pair(&core);
    let session = connect(&core, &token, "Anime RPG", 77);
    let (status, _) = call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&session, "CombatService", 148, 24, true));
    assert_eq!(status, 200);
    (core, token, session)
}

fn all_text(activity: &Activity) -> serde_json::Value {
    activity.to_json()
}

#[test]
fn vs_code_style_presence() {
    let (core, _, _) = editing_core("vscode", sharing_config());
    let activity = shown(&core);
    assert_eq!(activity.details.as_deref(), Some("In Anime RPG"));
    assert_eq!(activity.state.as_deref(), Some("Working on CombatService.luau:148:24"));
    assert_eq!(activity.large_image.as_deref(), Some("studio"));
    assert_eq!(activity.small_image.as_deref(), Some("modulescript"));
    assert_eq!(activity.small_text.as_deref(), Some("ModuleScript"));
    assert!(activity.start.is_some());
    assert!(activity.buttons.is_empty());
    let value = activity.to_json();
    assert_eq!(value["type"], 0);
    assert!(value["timestamps"]["start"].is_u64());
}

#[test]
fn viewing_is_distinguished_from_editing() {
    let (core, token, session) = editing_core("viewing", sharing_config());
    call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&session, "CombatService", 1, 1, false));
    assert_eq!(shown(&core).state.as_deref(), Some("Viewing CombatService.luau:1:1"));
}

#[test]
fn nothing_is_shared_before_setup_or_when_disabled() {
    let mut config = Config::default();
    assert!(!config.enabled && !config.setup_complete);
    config.enabled = true;
    config.validate();
    assert!(!config.enabled, "enabling without finishing setup must not stick");
    let (core, _, _) = editing_core("consent", config);
    assert_eq!(desired(&core), Desired::Clear(ClearReason::Disabled));
}

#[test]
fn hidden_fields_cannot_be_reached_through_templates() {
    let mut config = sharing_config();
    config.visibility.project = false;
    config.visibility.place = false;
    config.visibility.script_name = false;
    config.visibility.script_path = true;
    config.visibility.line = false;
    config.visibility.column = false;
    config.visibility.total_lines = false;
    config.visibility.line_percentage = false;
    config.templates.editing = Template {
        details: "{script} {script_name} {script_path} {project} {place}".into(),
        state: "{line}:{column} of {total_lines} ({line_percentage}) | {project} | {script_path}".into(),
    };
    let (core, _, _) = editing_core("leak", config);
    let activity = shown(&core);
    let assets = &all_text(&activity)["assets"];
    let text = format!("{:?} {:?} {} {}", activity.details, activity.state, assets["large_text"], assets["small_text"]);
    for secret in ["Combat", "Anime", "148", "24", "240", "ServerScriptService", "{", "nil"] {
        assert!(!text.contains(secret), "{secret} leaked in {text}");
    }
    assert_eq!(activity.details.as_deref(), Some("Editing a ModuleScript"));
    assert_eq!(activity.state, None);
}

#[test]
fn privacy_mode_overrides_templates_images_tooltips_and_buttons() {
    let mut config = sharing_config();
    config.visibility.buttons = true;
    config.visibility.script_path = true;
    config.buttons.experience = true;
    config.buttons.get_app = true;
    config.presence.large_image = LargeImage::Activity;
    config.templates.private =
        Template { details: "Private {project} {script} {script_path} {line}".into(), state: "{place} {activity}".into() };
    let (core, _, _) = editing_core("privacy", config);
    assert!(!shown(&core).buttons.is_empty());
    core.update_config(|c| c.privacy.privacy_mode = true);
    let activity = shown(&core);
    let text = all_text(&activity).to_string();
    for secret in ["Combat", "Anime", "148", "ServerScriptService", "ModuleScript", "modulescript", "roblox.com", "Editing"] {
        assert!(!text.contains(secret), "{secret} leaked in {text}");
    }
    assert_eq!(activity.details.as_deref(), Some("Working in Studio"));
    assert!(activity.buttons.is_empty());
    assert_eq!(activity.small_image.as_deref(), Some("private"));
    assert!(core.lock().rt.urgent, "privacy changes must be pushed without waiting");
}

#[test]
fn project_rules_alias_private_and_hide() {
    let (core, _, _) = editing_core("rules", sharing_config());
    core.update_config(|c| c.privacy.project_rules = parse_project_rules("Anime RPG = Project Sakura"));
    assert_eq!(shown(&core).details.as_deref(), Some("In Project Sakura"));
    core.update_config(|c| c.privacy.project_rules = parse_project_rules("private: Anime*"));
    assert_eq!(shown(&core).details.as_deref(), Some("Working on a private project"));
    core.update_config(|c| c.privacy.project_rules = parse_project_rules("hide: id:77"));
    assert_eq!(desired(&core), Desired::Clear(ClearReason::HiddenProject));
    core.update_config(|c| {
        c.privacy.project_rules.clear();
        c.privacy.list_mode = ListMode::Allowlist;
    });
    assert_eq!(shown(&core).details.as_deref(), Some("Working on a private project"));
}

#[test]
fn excluded_scripts_and_hide_all_metadata() {
    let (core, _, _) = editing_core("exclude", sharing_config());
    core.update_config(|c| c.privacy.script_exclusions = vec!["Combat*".into()]);
    let activity = shown(&core);
    assert_eq!(activity.details.as_deref(), Some("In Anime RPG"));
    assert_eq!(activity.state, None);
    core.update_config(|c| c.privacy.hide_all_metadata = true);
    let activity = shown(&core);
    assert_eq!((activity.details, activity.state, activity.small_image), (None, None, None));
}

#[test]
fn unicode_names_are_truncated_safely() {
    let mut config = sharing_config();
    config.presence.max_length = 20;
    let core = core_with(config, "unicode");
    let token = pair(&core);
    let session = connect(&core, &token, "ゲーム", 1);
    call(
        &core,
        "POST",
        "/v1/session/activity",
        Some(&token),
        script_activity(&session, "戦闘サービス戦闘サービス戦闘サービス", 3, 9, true),
    );
    let activity = shown(&core);
    let state = activity.state.unwrap();
    assert_eq!(state.chars().count(), 20);
    assert!(state.ends_with('\u{2026}'));
    assert_eq!(activity.details.as_deref(), Some("In ゲーム"));
}

#[test]
fn field_limits_hold_for_any_template() {
    let mut config = sharing_config();
    config.templates.editing = Template { details: "x".repeat(200), state: "a".into() };
    let (core, _, _) = editing_core("limits", config);
    let activity = shown(&core);
    assert_eq!(activity.details.unwrap().chars().count(), 128);
    assert_eq!(activity.state, None, "a one-character state is below Discord's minimum");
}

#[test]
fn buttons_are_validated_and_capped() {
    let mut config = sharing_config();
    config.visibility.buttons = true;
    config.buttons = Buttons {
        experience: true,
        profile: true,
        profile_url: "javascript:alert(1)".into(),
        get_app: true,
        custom: true,
        custom_label: "Portfolio".into(),
        custom_url: "https://example.com/me".into(),
    };
    let (core, token, _) = editing_core("buttons", config);
    let buttons = shown(&core).buttons;
    assert_eq!(buttons.len(), 2);
    assert_eq!(buttons[0], ("View Experience".to_owned(), "https://www.roblox.com/games/77".to_owned()));
    assert!(buttons.iter().all(|(_, url)| url.starts_with("https://")));
    // An unpublished place never gets an experience link.
    let unpublished = connect(&core, &token, "Draft", 0);
    call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&unpublished, "A", 1, 1, true));
    assert!(shown(&core).buttons.iter().all(|(label, _)| label != "View Experience"));
}

#[test]
fn most_recently_active_session_wins_and_closing_one_keeps_the_other() {
    let (core, token, first) = editing_core("multi", sharing_config());
    let second = connect(&core, &token, "Tower Defense", 88);
    call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&second, "Waves", 5, 1, true));
    assert_eq!(shown(&core).state.as_deref(), Some("Working on Waves.luau:5:1"));
    call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&first, "CombatService", 2, 2, true));
    assert_eq!(shown(&core).state.as_deref(), Some("Working on CombatService.luau:2:2"));
    assert_eq!(call(&core, "POST", "/v1/session/disconnect", Some(&token), json!({ "session_id": first })).0, 200);
    assert_eq!(shown(&core).state.as_deref(), Some("Working on Waves.luau:5:1"));
    call(&core, "POST", "/v1/session/disconnect", Some(&token), json!({ "session_id": second }));
    assert_eq!(desired(&core), Desired::Clear(ClearReason::NoSession));
}

#[test]
fn manual_foreground_and_ignored_session_selection() {
    let (core, token, first) = editing_core("select", sharing_config());
    let second = connect(&core, &token, "Tower Defense", 88);
    call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&second, "Waves", 5, 1, true));
    core.update_config(|c| c.sessions.mode = SessionMode::Manual);
    core.lock().sessions.manual = Some(first.clone());
    assert!(shown(&core).details.unwrap().ends_with("Anime RPG"));
    core.update_config(|c| c.sessions.mode = SessionMode::MostRecentlyOpened);
    assert!(shown(&core).details.unwrap().ends_with("Tower Defense"));
    core.update_config(|c| c.sessions.mode = SessionMode::Foreground);
    let mut env = env_at(Instant::now());
    env.foreground = Foreground::Studio("Anime RPG - Roblox Studio".into());
    let Desired::Show(activity) = core.lock().resolve(&env).0.desired else { panic!() };
    assert!(activity.details.unwrap().ends_with("Anime RPG"));
    core.update_config(|c| c.sessions.mode = SessionMode::MostRecentlyActive);
    core.lock().sessions.get_mut(&second).unwrap().ignored = true;
    assert!(shown(&core).details.unwrap().ends_with("Anime RPG"));
}

#[test]
fn manual_mode_waits_without_an_available_selection() {
    let (core, token, first) = editing_core("manual-waits", sharing_config());
    let second = connect(&core, &token, "Tower Defense", 88);
    core.update_config(|c| c.sessions.mode = SessionMode::Manual);
    assert_eq!(desired(&core), Desired::Clear(ClearReason::NoManualSession));
    core.lock().sessions.manual = Some(first.clone());
    core.lock().sessions.get_mut(&first).unwrap().ignored = true;
    assert_eq!(desired(&core), Desired::Clear(ClearReason::NoManualSession));
    assert_eq!(call(&core, "POST", "/v1/session/disconnect", Some(&token), json!({ "session_id": first })).0, 200);
    assert!(core.lock().sessions.get(&second).is_some());
    assert_eq!(desired(&core), Desired::Clear(ClearReason::NoManualSession));
}

#[test]
fn confirmed_background_windows_survive_delayed_heartbeats() {
    let (core, token, first) = editing_core("background", sharing_config());
    let second = connect(&core, &token, "Tower Defense", 88);
    let later = Instant::now() + Duration::from_secs(90);
    let mut state = core.lock();
    assert!(state.sessions.confirm_open_windows(vec!["Anime RPG - Roblox Studio".into()]));
    assert!(state.resolve(&env_at(later)).1);
    assert!(state.sessions.get(&first).is_some());
    assert!(state.sessions.get(&second).is_none());
    assert!(state.sessions.confirm_open_windows(Vec::new()));
    assert!(state.resolve(&env_at(later)).1);
    assert!(state.sessions.is_empty());
}

#[test]
fn sessions_expire_without_heartbeats() {
    let (core, token, session) = editing_core("expiry", sharing_config());
    let later = Instant::now() + Duration::from_secs(44);
    let (resolved, swept) = core.lock().resolve(&env_at(later));
    assert!(!swept && matches!(resolved.desired, Desired::Show(_)));
    assert!(resolved.deadline.is_some(), "the worker must be told when to look again");
    let (resolved, swept) = core.lock().resolve(&env_at(later + Duration::from_secs(2)));
    assert!(swept);
    assert_eq!(resolved.desired, Desired::Clear(ClearReason::NoSession));
    // The plugin is told to reconnect.
    assert_eq!(call(&core, "POST", "/v1/session/heartbeat", Some(&token), json!({ "session_id": session })).0, 404);
}

#[test]
fn idle_behaviours() {
    let (core, _, _) = editing_core("idle", sharing_config());
    let later = env_at(Instant::now() + Duration::from_secs(301));
    core.lock().sessions.iter().for_each(|_| {});
    // Keep the session alive past the idle timeout.
    let resolve = |core: &Core| {
        let mut state = core.lock();
        let id = state.sessions.iter().next().unwrap().id.clone();
        state.sessions.get_mut(&id).unwrap().last_seen = later.now;
        state.resolve(&later).0.desired
    };
    let Desired::Show(activity) = resolve(&core) else { panic!() };
    assert_eq!(activity.details.as_deref(), Some("Idle in Roblox Studio"));
    assert_eq!(activity.small_image.as_deref(), Some("idle"));
    core.update_config(|c| c.idle.behavior = IdleBehavior::Hide);
    assert_eq!(resolve(&core), Desired::Clear(ClearReason::Idle));
    core.update_config(|c| c.idle.behavior = IdleBehavior::KeepLast);
    let Desired::Show(activity) = resolve(&core) else { panic!() };
    assert_eq!(activity.details.as_deref(), Some("In Anime RPG"));
    core.update_config(|c| {
        c.idle.behavior = IdleBehavior::ShowIdle;
        c.idle.enabled = false;
    });
    let Desired::Show(activity) = resolve(&core) else { panic!() };
    assert_eq!(activity.details.as_deref(), Some("In Anime RPG"));
}

#[test]
fn a_focused_script_stays_visible_and_idle_recovery_checks_again_in_one_second() {
    let (core, token, id) = editing_core("focus-idle", sharing_config());
    let mut later = env_at(Instant::now() + Duration::from_secs(301));
    later.foreground = Foreground::Studio("Anime RPG - Roblox Studio".into());
    later.system_idle = Some(Duration::from_secs(301));
    core.lock().sessions.get_mut(&id).unwrap().last_seen = later.now;

    let Desired::Show(activity) = core.lock().resolve(&later).0.desired else { panic!() };
    assert_eq!(activity.details.as_deref(), Some("In Anime RPG"));

    call(&core, "POST", "/v1/session/activity", Some(&token), json!({ "session_id": id, "activity": { "kind": "studio" } }));
    core.lock().sessions.get_mut(&id).unwrap().last_seen = later.now;
    let resolved = core.lock().resolve(&later).0;
    let Desired::Show(activity) = resolved.desired else { panic!() };
    assert_eq!(activity.details.as_deref(), Some("Idle in Roblox Studio"));
    assert_eq!(resolved.deadline, Some(later.now + Duration::from_secs(1)));

    later.now += Duration::from_secs(1);
    later.system_idle = Some(Duration::ZERO);
    let Desired::Show(activity) = core.lock().resolve(&later).0.desired else { panic!() };
    assert_eq!(activity.details.as_deref(), Some("Not in a script"));
}

#[test]
fn recent_windows_input_in_studio_prevents_idle() {
    let (core, _, _) = editing_core("input", sharing_config());
    let mut later = env_at(Instant::now() + Duration::from_secs(301));
    later.foreground = Foreground::Studio("Anime RPG - Roblox Studio".into());
    later.system_idle = Some(Duration::from_secs(3));
    let mut state = core.lock();
    let id = state.sessions.iter().next().unwrap().id.clone();
    state.sessions.get_mut(&id).unwrap().last_seen = later.now;
    let Desired::Show(activity) = state.resolve(&later).0.desired else { panic!() };
    assert_eq!(activity.details.as_deref(), Some("In Anime RPG"));
    later.foreground = Foreground::Other;
    let Desired::Show(activity) = state.resolve(&later).0.desired else { panic!() };
    assert_eq!(activity.details.as_deref(), Some("Idle in Roblox Studio"));
    state.config.idle.hide_when_unfocused = true;
    assert_eq!(state.resolve(&later).0.desired, Desired::Clear(ClearReason::Unfocused));
}

#[test]
fn playtest_takes_priority_and_ends_cleanly() {
    let (core, token, _) = editing_core("playtest", sharing_config());
    let place = json!({ "place_name": "Anime RPG", "place_id": 77 });
    let (_, body) = call(&core, "POST", "/v1/playtest", Some(&token), json!({ "mode": "play", "place": place }));
    assert_eq!(body["matched"], true);
    assert_eq!(shown(&core).details.as_deref(), Some("Playtesting Anime RPG"));
    call(&core, "POST", "/v1/playtest", Some(&token), json!({ "mode": "run", "place": place }));
    assert_eq!(shown(&core).small_text.as_deref(), Some("Running a simulation"));
    call(&core, "POST", "/v1/playtest", Some(&token), json!({ "place": place }));
    assert_eq!(shown(&core).details.as_deref(), Some("In Anime RPG"));
    let (_, body) = call(&core, "POST", "/v1/playtest", Some(&token), json!({ "mode": "play", "place": { "place_id": 5 } }));
    assert_eq!(body["matched"], false);
}

#[test]
fn building_never_claims_more_than_is_known() {
    let (core, token, session) = editing_core("build", sharing_config());
    let post = |activity| call(&core, "POST", "/v1/session/activity", Some(&token), json!({ "session_id": session, "activity": activity }));
    post(json!({ "kind": "build", "container": "Workspace", "active": true }));
    assert_eq!(shown(&core).details.as_deref(), Some("Building in Workspace"));
    post(json!({ "kind": "build", "active": true }));
    assert_eq!(shown(&core).details.as_deref(), Some("Building"));
    post(json!({ "kind": "studio" }));
    assert_eq!(shown(&core).details.as_deref(), Some("Not in a script"));
    core.update_config(|c| c.presence.manual_activity = "Animating".into());
    assert_eq!(shown(&core).details.as_deref(), Some("Animating"));
    post(json!({ "kind": "command_bar", "active": true }));
    assert_eq!(shown(&core).details.as_deref(), Some("Animating"), "command bar status is off by default");
    core.update_config(|c| c.visibility.command_bar_status = true);
    assert_eq!(shown(&core).details.as_deref(), Some("Using the command bar"));
}

#[test]
fn timer_modes_and_resets() {
    let (core, token, session) = editing_core("timer", sharing_config());
    let id = session.clone();
    {
        let mut state = core.lock();
        let anchors = &mut state.sessions.get_mut(&id).unwrap().anchors;
        anchors.session = 1000;
        anchors.timer = 1000;
        anchors.script = 2000;
        anchors.activity = 3000;
        state.rt.sharing_since = 4000;
    }
    let start = |core: &Core| shown(core).start;
    assert_eq!(start(&core), Some(1000));
    core.update_config(|c| c.timer.mode = TimerMode::Script);
    assert_eq!(start(&core), Some(2000));
    core.update_config(|c| c.timer.mode = TimerMode::Activity);
    assert_eq!(start(&core), Some(3000));
    core.update_config(|c| c.timer.mode = TimerMode::Sharing);
    assert_eq!(start(&core), Some(4000));
    core.update_config(|c| c.visibility.elapsed = false);
    assert_eq!(start(&core), None);
    core.update_config(|c| {
        c.visibility.elapsed = true;
        c.timer.mode = TimerMode::Session;
        c.timer.reset_on_script_switch = true;
    });
    // Moving the cursor in the same script must not restart the timer; switching scripts must.
    call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&session, "CombatService", 9, 9, true));
    assert_eq!(start(&core), Some(1000));
    call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&session, "Other", 1, 1, true));
    assert!(start(&core).unwrap() > 1_600_000_000);
    core.lock().sessions.get_mut(&id).unwrap().anchors.timer = 1000;
    core.reset_timer();
    assert!(start(&core).unwrap() > 1_600_000_000);
}

#[test]
fn pausing_clears_and_resumes_on_its_own() {
    let (core, _, _) = editing_core("pause", sharing_config());
    core.pause(Some(Duration::from_secs(600)));
    let now = Instant::now();
    let (resolved, _) = core.lock().resolve(&env_at(now));
    assert_eq!(resolved.desired, Desired::Clear(ClearReason::Paused));
    assert!(resolved.deadline.is_some());
    let (resolved, _) = {
        let mut state = core.lock();
        let id = state.sessions.iter().next().unwrap().id.clone();
        let later = now + Duration::from_secs(601);
        state.sessions.get_mut(&id).unwrap().last_seen = later;
        state.sessions.get_mut(&id).unwrap().last_active = later;
        state.resolve(&env_at(later))
    };
    assert!(matches!(resolved.desired, Desired::Show(_)));
    core.pause(None);
    assert_eq!(desired(&core), Desired::Clear(ClearReason::Paused));
    core.resume();
    assert!(matches!(desired(&core), Desired::Show(_)));
}

#[test]
fn presets_produce_clean_text_for_every_activity() {
    for preset in Preset::ALL {
        let mut config = sharing_config();
        config.apply_preset(*preset);
        let (core, token, session) = editing_core("presets", config);
        let reports = [
            json!({ "kind": "studio" }),
            json!({ "kind": "build", "active": true }),
            json!({ "kind": "script", "script": {}, "active": true }),
            json!({ "kind": "script", "script": { "name": "A", "editing": true }, "active": true }),
        ];
        for report in reports {
            call(&core, "POST", "/v1/session/activity", Some(&token), json!({ "session_id": session, "activity": report }));
            let activity = shown(&core);
            let details = activity.details.clone().unwrap();
            for text in [Some(details), activity.state.clone()].into_iter().flatten() {
                assert!(!text.contains('{') && !text.contains("nil") && !text.contains("null"), "{preset:?}: {text}");
                assert!(!text.starts_with('|') && !text.ends_with('|') && !text.contains("  "), "{preset:?}: {text}");
                assert!((2..=128).contains(&text.chars().count()));
            }
        }
    }
}
