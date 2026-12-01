//! The API used by the separate settings window.

mod common;

use common::*;
use serde_json::json;

#[test]
fn the_settings_api_needs_its_own_token() {
    let core = core_with(sharing_config(), "ui-auth");
    core.publish_ui_endpoint(47821);
    let ui_token = core.lock().ui_token.clone().unwrap();
    let plugin_token = pair(&core);

    assert_eq!(call(&core, "GET", "/ui/v1/state", None, json!({})).0, 401);
    assert_eq!(call(&core, "GET", "/ui/v1/state", Some(&plugin_token), json!({})).0, 401);
    assert_eq!(call(&core, "GET", "/ui/v1/state", Some(&ui_token), json!({})).0, 200);
    // And the settings token is no use on the plugin's endpoints.
    assert_eq!(call(&core, "POST", "/v1/session/heartbeat", Some(&ui_token), json!({ "session_id": "x" })).0, 401);
}

#[test]
fn nothing_answers_before_a_token_exists() {
    let core = core_with(sharing_config(), "ui-none");
    assert_eq!(call(&core, "GET", "/ui/v1/state", Some(""), json!({})).0, 401);
}

#[test]
fn settings_round_trip_through_the_api() {
    let core = core_with(sharing_config(), "ui-config");
    core.publish_ui_endpoint(47821);
    let token = core.lock().ui_token.clone().unwrap();

    let (status, state) = call(&core, "GET", "/ui/v1/state", Some(&token), json!({}));
    assert_eq!(status, 200);
    let mut config = state["config"].clone();
    assert_eq!(config["privacy"]["privacy_mode"], false);
    config["privacy"]["privacy_mode"] = json!(true);
    let (status, state) = call(&core, "POST", "/ui/v1/config", Some(&token), config);
    assert_eq!(status, 200, "{state}");
    assert!(core.lock().config.privacy.privacy_mode);
    assert_eq!(state["config"]["privacy"]["privacy_mode"], true);

    assert_eq!(call(&core, "POST", "/ui/v1/config", Some(&token), json!({ "enabled": "yes" })).0, 400);
    assert!(core.lock().config.privacy.privacy_mode, "a rejected document changes nothing");
}

#[test]
fn actions_pause_resume_and_pair() {
    let core = core_with(sharing_config(), "ui-actions");
    core.publish_ui_endpoint(47821);
    let token = core.lock().ui_token.clone().unwrap();

    let (_, state) = call(&core, "POST", "/ui/v1/action", Some(&token), json!({ "action": "pause", "seconds": 0 }));
    assert_eq!(state["pause"], 3);
    let (_, state) = call(&core, "POST", "/ui/v1/action", Some(&token), json!({ "action": "resume" }));
    assert_eq!(state["pause"], 0);
    let (_, state) = call(&core, "POST", "/ui/v1/action", Some(&token), json!({ "action": "pair" }));
    assert_eq!(state["pairing"]["code"].as_str().map(str::len), Some(6));
    assert_eq!(call(&core, "POST", "/ui/v1/action", Some(&token), json!({ "action": "format_disk" })).0, 400);
}

#[test]
fn settings_polling_is_not_rate_limited_but_strangers_are() {
    let core = core_with(sharing_config(), "ui-rate");
    core.publish_ui_endpoint(47821);
    let token = core.lock().ui_token.clone().unwrap();
    for _ in 0..500 {
        assert_eq!(call(&core, "GET", "/ui/v1/state", Some(&token), json!({})).0, 200);
    }
    let refused = (0..500).map(|_| call(&core, "GET", "/ui/v1/state", Some("wrong"), json!({})).0).filter(|s| *s == 429).count();
    assert!(refused > 0, "guessing at the settings token runs into the rate limit");
}
