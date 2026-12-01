#![allow(clippy::field_reassign_with_default)]

mod common;

use std::time::Duration;

use common::*;
use serde_json::json;
use studio_presence::app::{DiscordStatus, Published};

#[test]
fn studio_to_discord_flow_with_dedup_privacy_and_shutdown() {
    let mut config = sharing_config();
    config.presence.update_interval_secs = 5;
    let core = core_with(config, "e2e");
    let discord = MockDiscord::running();
    let worker = spawn_worker(&core, &discord);
    let token = pair(&core);

    // No Studio session: nothing to publish, so Discord is never contacted.
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(discord.0.lock().unwrap().handshakes, 0);

    let session = connect(&core, &token, "Anime RPG", 77);
    assert!(discord.wait_for(|d| d.activities.len() == 1));
    assert_eq!(discord.last().unwrap().unwrap()["details"], "Not in a script");
    assert_eq!(core.lock().rt.discord, DiscordStatus::Connected);

    // Heartbeats and identical reports cause no further updates.
    for _ in 0..5 {
        call(&core, "POST", "/v1/session/heartbeat", Some(&token), json!({ "session_id": session }));
        call(&core, "POST", "/v1/session/activity", Some(&token), json!({ "session_id": session, "activity": { "kind": "studio" } }));
    }
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(discord.activities().len(), 1);

    // Opening a script changes the first line, so it goes out at once. The cursor moves
    // that follow are coalesced: the spacing interval has not elapsed.
    for line in 1..=30 {
        call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&session, "CombatService", line, 1, true));
    }
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(discord.activities().len(), 2);
    assert_eq!(discord.last().unwrap().unwrap()["details"], "In Anime RPG");

    // Turning on privacy mode is pushed immediately and carries no names.
    core.update_config(|c| c.privacy.privacy_mode = true);
    assert!(discord.wait_for(|d| d.activities.len() == 3));
    let private = discord.last().unwrap().unwrap().to_string();
    assert!(!private.contains("Combat") && !private.contains("Anime"), "{private}");
    assert!(matches!(core.lock().rt.published, Published::Showing(_)));

    // Disabling clears the presence.
    core.update_config(|c| c.enabled = false);
    assert!(discord.wait_for(|d| d.activities.len() == 4 && d.activities[3].is_none()));

    core.update_config(|c| {
        c.enabled = true;
        c.privacy.privacy_mode = false;
    });
    assert!(discord.wait_for(|d| d.activities.len() == 5));
    assert_eq!(discord.last().unwrap().unwrap()["details"], "In Anime RPG");
    assert_eq!(discord.last().unwrap().unwrap()["state"], "Working on CombatService.luau:30:1");

    // A normal exit clears the presence and stops the worker.
    core.request_shutdown();
    worker.join().unwrap();
    assert_eq!(discord.last(), Some(None));
}

#[test]
fn fastest_publishes_each_cursor_position_when_discord_has_capacity() {
    let core = core_with(sharing_config(), "fast-cursor");
    let discord = MockDiscord::running();
    let worker = spawn_worker(&core, &discord);
    let token = pair(&core);
    let session = connect(&core, &token, "Anime RPG", 77);
    assert!(discord.wait_for(|d| d.activities.len() == 1));

    for (line, column, expected) in [
        (1, 1, "Working on CombatService.luau:1:1"),
        (2, 1, "Working on CombatService.luau:2:1"),
        (2, 3, "Working on CombatService.luau:2:3"),
    ] {
        call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&session, "CombatService", line, column, true));
        assert!(wait_until(|| discord.last().flatten().is_some_and(|activity| activity["state"] == expected)));
    }

    call(&core, "POST", "/v1/session/activity", Some(&token), script_activity(&session, "Inventory", 7, 3, true));
    assert!(wait_until(|| discord.last().flatten().is_some_and(|activity| activity["state"] == "Working on Inventory.luau:7:3")));

    core.request_shutdown();
    worker.join().unwrap();
}

#[test]
fn reconnects_after_discord_restarts_and_restores_the_presence() {
    let core = core_with(sharing_config(), "reconnect");
    let discord = MockDiscord::default();
    let worker = spawn_worker(&core, &discord);
    let token = pair(&core);
    connect(&core, &token, "Anime RPG", 77);

    // Discord is not running yet.
    assert!(wait_until(|| core.lock().rt.discord == DiscordStatus::NotRunning));
    assert!(discord.activities().is_empty());

    // It starts; the next backoff attempt (one second) connects and publishes.
    discord.set_running(true);
    assert!(wait_until(|| discord.activities().len() == 1));

    // It restarts: the old pipe dies, and the same presence is restored on the new one.
    discord.set_running(false);
    core.wake_worker();
    assert!(wait_until(|| core.lock().rt.discord == DiscordStatus::NotRunning));
    discord.set_running(true);
    core.request_reconnect();
    assert!(wait_until(|| discord.activities().len() == 2));
    let activities = discord.activities();
    assert_eq!(activities[0].as_ref().unwrap()["details"], activities[1].as_ref().unwrap()["details"]);
    assert_eq!(
        activities[0].as_ref().unwrap()["timestamps"],
        activities[1].as_ref().unwrap()["timestamps"],
        "the timer survives a reconnect"
    );
    assert_eq!(discord.0.lock().unwrap().handshakes, 2);

    core.request_shutdown();
    worker.join().unwrap();
}

#[test]
fn invalid_application_id_is_reported() {
    let core = core_with(sharing_config(), "appid");
    let discord = MockDiscord::running();
    discord.0.lock().unwrap().reject_application = true;
    let worker = spawn_worker(&core, &discord);
    let token = pair(&core);
    connect(&core, &token, "Anime RPG", 77);
    assert!(wait_until(|| core.lock().rt.discord == DiscordStatus::InvalidApplicationId));
    assert!(discord.activities().is_empty());
    core.request_shutdown();
    worker.join().unwrap();
}

#[test]
fn manual_connect_only_when_auto_connect_is_off() {
    let mut config = sharing_config();
    config.general.auto_connect_discord = false;
    let core = core_with(config, "manual");
    let discord = MockDiscord::running();
    let worker = spawn_worker(&core, &discord);
    let token = pair(&core);
    connect(&core, &token, "Anime RPG", 77);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(discord.0.lock().unwrap().handshakes, 0);
    core.request_reconnect();
    assert!(wait_until(|| discord.activities().len() == 1));
    core.request_shutdown();
    worker.join().unwrap();
}

fn wait_until(check: impl Fn() -> bool) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    while std::time::Instant::now() < deadline {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}
