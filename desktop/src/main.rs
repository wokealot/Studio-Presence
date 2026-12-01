//! StudioPresence companion entry point.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    if std::env::args().any(|arg| arg == "--install-plugin") {
        use studio_presence::{app::Core, config::Paths, uiapi};
        let core = Core::load(Paths::for_current_user());
        if !uiapi::install_plugin(&core) {
            std::process::exit(1);
        }
        return;
    }
    ui::run();
}

/// The interface is Windows only. Elsewhere the core runs headless, which is
/// enough to develop and exercise the protocol against a local Discord client.
#[cfg(not(windows))]
fn main() {
    use std::sync::Arc;
    use studio_presence::{app::Core, brand, config::Paths, discord, platform, server};

    let core = Arc::new(Core::load(Paths::for_current_user()));
    let port = core.lock().config.general.port;
    let _server = server::start(Arc::clone(&core), port);
    core.publish_ui_endpoint(port);
    println!("{} {} running headless on 127.0.0.1:{port}", brand::APP_NAME, brand::APP_VERSION);
    if std::env::args().any(|a| a == "--pair") {
        if let Some(code) = core.begin_pairing() {
            println!("pairing code: {code}");
        }
    }
    discord::run(core, Box::new(platform::DiscordConnector), brand::DISCORD_APPLICATION_ID, platform::system_idle);
}
