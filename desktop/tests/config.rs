#![allow(clippy::field_reassign_with_default)]

mod common;

use common::temp_dir;
use studio_presence::config::*;

#[test]
fn defaults_are_private_by_default() {
    let config = Config::default();
    assert!(!config.enabled && !config.setup_complete);
    assert!(!config.visibility.script_path && !config.visibility.buttons);
    let b = &config.buttons;
    assert!(!b.experience && !b.profile && !b.get_app && !b.custom);
    assert!(!config.general.check_updates_on_start);
}

#[test]
fn round_trips_through_disk() {
    let paths = Paths::in_dir(&temp_dir("roundtrip"));
    let mut config = Config::default();
    config.setup_complete = true;
    config.enabled = true;
    config.presence.max_length = 64;
    config.templates.editing.details = "Hacking on {script} — ünïcode".into();
    config.privacy.script_exclusions = vec!["*Secret*".into()];
    save(&paths, &config).unwrap();
    let loaded = load(&paths);
    assert!(loaded.note.is_none());
    assert_eq!(loaded.config, config);
    let leftovers: Vec<_> = std::fs::read_dir(&paths.config_dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(leftovers.len(), 1, "no temporary files remain: {leftovers:?}");
}

#[test]
fn missing_file_gives_defaults_silently() {
    let loaded = load(&Paths::in_dir(&temp_dir("missing")));
    assert!(loaded.note.is_none());
    assert_eq!(loaded.config, Config::default());
}

#[test]
fn corrupted_file_is_kept_aside_and_replaced() {
    let paths = Paths::in_dir(&temp_dir("corrupt"));
    for garbage in ["{ \"enabled\": tru", "[1,2,3]", "", "\u{0}\u{1}"] {
        std::fs::write(paths.config_file(), garbage).unwrap();
        let loaded = load(&paths);
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.note.is_some());
        assert!(!paths.config_file().exists());
    }
    let kept = std::fs::read_dir(&paths.config_dir).unwrap().count();
    assert!(kept >= 1, "the broken file is preserved for the user");
}

#[test]
fn unknown_and_missing_fields_are_tolerated() {
    let config = Config::from_json(
        r#"{ "schema": 1, "setup_complete": true, "enabled": true, "future_field": 5, "presence": { "max_length": 40 } }"#,
    )
    .unwrap();
    assert!(config.enabled);
    assert_eq!(config.presence.max_length, 40);
    assert_eq!(config.presence.update_interval_secs, Presence::default().update_interval_secs);
}

#[test]
fn migrates_schema_zero() {
    let config = Config::from_json(r#"{ "port": 50123, "setup_complete": true }"#).unwrap();
    assert_eq!(config.schema, SCHEMA_VERSION);
    assert_eq!(config.general.port, 50123);
    assert!(matches!(Config::from_json(r#"{ "schema": 999 }"#), Err(ConfigError::Newer(999))));
}

#[test]
fn validation_clamps_out_of_range_values() {
    let mut config = Config::from_json(
        r#"{ "schema": 1, "presence": { "max_length": 9999, "update_interval_secs": 0 }, "general": { "port": 80 },
             "idle": { "timeout_secs": 1 }, "tuning": { "heartbeat_secs": 1, "session_timeout_secs": 1 } }"#,
    )
    .unwrap();
    assert_eq!(config.presence.max_length, 128);
    assert_eq!(config.presence.update_interval_secs, 4);
    assert_eq!(config.general.port, studio_presence::brand::DEFAULT_PORT);
    assert_eq!(config.idle.timeout_secs, 30);
    assert_eq!(config.tuning.session_timeout_secs, 10);
    assert!(!config.validate(), "a validated config is stable");
}

#[test]
fn sections_reset_independently() {
    let mut config = Config::default();
    config.privacy.privacy_mode = true;
    config.presence.max_length = 30;
    config.appearance.theme = Theme::Light;
    config.reset_section(Section::Presence);
    assert_eq!(config.presence.max_length, 128);
    assert!(config.privacy.privacy_mode && config.appearance.theme == Theme::Light);
    config.reset_section(Section::Privacy);
    assert!(!config.privacy.privacy_mode);
}

#[test]
fn exported_settings_contain_no_secret() {
    let core = common::core_with(common::sharing_config(), "export");
    let token = common::pair(&core);
    let exported = core.lock().config.to_json();
    assert!(!exported.contains(&token));
    assert!(!core.diagnostic_report().contains(&token));
    // The token survives a restart through the protected store, not through the settings file.
    assert_eq!(studio_presence::security::load_token(&core.paths), Some(token));
}
