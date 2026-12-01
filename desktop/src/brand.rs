//! Every user-visible name, identifier and URL lives here so the project can be
//! renamed or pointed at a different Discord application by editing one file.

pub const APP_NAME: &str = "Studio Presence";
/// Name without spaces, for folders, file names and identifiers.
pub const APP_ID: &str = "StudioPresence";
/// Lowercase identifier used for directories, window classes and the health endpoint.
pub const APP_SLUG: &str = "studiopresence";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_TAGLINE: &str = "Roblox Studio \u{2192} Discord";
pub const APP_DESCRIPTION: &str = "Shows what you are working on in Roblox Studio as Discord Rich Presence.";

/// Discord application ("client") ID shared by every user of this build.
/// Create an application at https://discord.com/developers/applications and
/// paste its Application ID here, or set `STUDIOPRESENCE_DISCORD_APP_ID` when
/// building (the release workflow does this). See docs/DISCORD_SETUP.md.
pub const DISCORD_APPLICATION_ID: &str = match option_env!("STUDIOPRESENCE_DISCORD_APP_ID") {
    Some(id) => id,
    None => "1577262306780389426",
};

/// Rich Presence art asset keys. Upload images under exactly these names in the
/// Discord developer portal (Rich Presence > Art Assets). An empty key means
/// "not uploaded"; the presence then falls back to `ASSET_APP` or to no image.
/// Images are loaded by Discord from this folder of the repository, so nothing
/// has to be uploaded to the Discord application.
pub const ASSET_BASE_URL: &str = "https://raw.githubusercontent.com/wokealot/Studio-Presence/main/assets/discord/";
pub const ASSET_APP: &str = "studio";
pub const ASSET_LUAU: &str = "luau";
pub const ASSET_SCRIPT: &str = "script";
pub const ASSET_LOCAL_SCRIPT: &str = "localscript";
pub const ASSET_MODULE_SCRIPT: &str = "modulescript";
pub const ASSET_BUILDING: &str = "building";
pub const ASSET_PLAYTESTING: &str = "playtesting";
pub const ASSET_IDLE: &str = "idle";
pub const ASSET_PRIVATE: &str = "private";

pub const GITHUB_OWNER: &str = "wokealot";
pub const GITHUB_REPO: &str = "Studio-Presence";
pub const REPO_URL: &str = "https://github.com/wokealot/Studio-Presence";
pub const ISSUES_URL: &str = "https://github.com/wokealot/Studio-Presence/issues/new/choose";
pub const RELEASES_URL: &str = "https://github.com/wokealot/Studio-Presence/releases/latest";
pub const PLUGIN_STORE_URL: &str = "https://create.roblox.com/store/asset/0";
/// The settings window program, installed next to the tray app.
pub const SETTINGS_EXE: &str = "StudioPresenceSettings.exe";
pub const LICENSE_NAME: &str = "MIT License";
pub const DISCLAIMER: &str = "Studio Presence is an unofficial community project. It is not affiliated with, endorsed by, or sponsored by Roblox Corporation or Discord Inc.";

pub const DEFAULT_PORT: u16 = 47_821;
/// Executable name Studio runs as; used only to tell whether the foreground window is Studio.
pub const STUDIO_PROCESS_NAME: &str = "RobloxStudioBeta.exe";
pub const SINGLE_INSTANCE_MUTEX: &str = "Local\\StudioPresence.SingleInstance";
pub const STARTUP_VALUE_NAME: &str = "StudioPresence";
/// Name Discord shows after "Playing". It is the name of the Discord application
/// itself and is set in the developer portal, not by this program.
pub const DISCORD_DISPLAY_NAME: &str = "Roblox Studio";

/// The Studio plugin built from `plugin/`, empty when it was not built before the app.
pub const PLUGIN_FILE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plugin.rbxmx"));
pub const PLUGIN_FILE_NAME: &str = "StudioPresence.rbxmx";
pub const LEGACY_PLUGIN_FILE_NAME: &str = "StudioPresence.rbxm";
