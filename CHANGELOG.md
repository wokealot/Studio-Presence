# Changelog

All notable changes are listed here. The project follows [Semantic Versioning](https://semver.org).

## 0.2.7

- Restore local plugin connectivity on current Roblox Studio versions by using `localhost`.
- Avoid repeatedly reading the same source line while the cursor is stationary, without slowing cursor updates or breaking Unicode positions.
- Skip redundant plugin panel redraws while cursor-only activity is changing.
- Retry transient failures when changing privacy or sharing settings, preserving the newest user choice.
- Reduce temporary allocations for incoming activity and playtest reports without changing the wire protocol.

## 0.2.6

- Keep a focused script visible and recover from idle sooner.
- Preserve activity through refreshes and clear command bar status when you return to a script.
- Coalesce cursor bursts while sending script and place changes immediately.
- Keep the selected session on reconnect and use the bundled credentials for playtests.

## 0.2.5

- Show when a Studio window needs to be selected instead of saying Discord is unavailable.
- Show live sharing once Discord acknowledges the activity.

## 0.2.4

- Show background and minimized Studio windows in Sessions.
- Keep manual selection from switching to another window.
- Retry rejected check-ins and limit waits for Discord replies.
- Remove manual pairing controls from Settings.

## 0.2.3

- Keep cursor positions through temporary Studio read failures.
- Give script and place changes priority when Discord is busy.
- Clear presence sooner when Roblox Studio closes.
- Match the VS Code-style layout and show when no script is open.
- Simplify setup and settings. Manual pairing is in Advanced.

## 0.2.2

- Faster script, place and cursor updates in Discord.
- The bundled Studio plugin connects without a code.
- Install updates from Settings, or opt in to updates at startup.

## 0.2.1

- Presence updates right away when you switch scripts or activity (used to lag badly)
- Line and column show while viewing a script too, not only while typing
- Fixed the question mark image on Discord. Images load by themselves now, nothing to upload
- Plugin panel is simpler: reconnect, help and the connect button only show up when they're needed

## 0.2.0

- New settings window, rebuilt with Slint: darker navy look, Inter font, proper icons, animated toggles, real dropdowns
- The settings window is now its own program. It only runs while it's open, the tray app stays as small as before
- New app icon
- Tray menu follows the dark theme
- Clicking the tray icon once opens the window
- Portable download is a zip now (two exes that need to stay together)

## 0.1.2

- Fixed the Studio plugin panel not opening ("Status is not a valid member of ModuleScript")
- If the panel ever fails to load, presence tracking keeps working anyway

## 0.1.1

- Discord card uses the real Discord logo now
- Fixed the app name getting cut off in the sidebar
- Releases get published automatically when the version changes

## 0.1.0

First release.

- Shows what you're doing in Studio on Discord: the script you're in, `line:column`, project, time spent. Also building, playtesting and idle
- Edit the presence text however you want, or pick one of the presets
- Privacy mode, per-project rules and aliases, hide specific scripts
- Pair the plugin with the app using a 6-digit code
- Works with multiple Studio windows open
- Small native Windows app that sits in the tray, plugin is bundled in
- Installer doesn't need admin
