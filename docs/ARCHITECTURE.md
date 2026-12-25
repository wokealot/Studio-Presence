# Architecture

```
Roblox Studio plugin (Luau)  --HTTP localhost-->  Desktop app (Rust)  --named pipe-->  Discord
 tracks editor & activity                          sessions, privacy,                   discord-ipc-0..9
 filters by policy                                 templates, rate limits
```

## Desktop app (`desktop/`)

| Module | Job |
|---|---|
| `brand.rs` | Every name, URL, Discord application ID and asset key, in one place for renaming. |
| `protocol.rs` | Wire types (protocol v1), strict JSON (unknown fields rejected), sanitising. |
| `http.rs` | Minimal HTTP/1.1 reader/writer with hard size and time limits. |
| `server.rs` | Loopback API: auth, origin/host checks, rate limit, routing. One thread, blocking accept. |
| `security.rs` | Pairing codes, tokens (OS RNG), constant-time compare, DPAPI token storage, rate limiter. |
| `sessions.rs` | One entry per Studio window: activity, heartbeat, timer anchors, selection modes. |
| `privacy.rs` | Project rules, allow/block lists, wildcards, script exclusions. Pure functions. |
| `formatter.rs` | Template rendering that drops unavailable parts and separators. |
| `presence.rs` | Pure function: settings + selected session → Discord activity or "clear, because…". |
| `discord.rs` | Discord IPC client, deduplication, rate limiting, reconnect with capped backoff. |
| `config.rs` | Settings: defaults, validation, migration, atomic writes, corruption recovery. |
| `app.rs` | Shared state behind a mutex, condition-variable wakeups, settings changes. |
| `platform/` | All OS calls (Windows: DPAPI, BCrypt RNG, named pipes, registry, WinHTTP, foreground window). |
| `uiapi.rs` | The `/ui/v1/*` endpoints the settings window uses: one state snapshot, replace settings, named actions. |
| `ui/` (binary) | Hidden owner window, tray icon and menu. Starts the settings window on demand. |

**Threads:** the UI thread (message loop, tray), the HTTP thread (blocked in `accept`), the Discord worker (blocked on a condition variable until something changes or a known deadline passes), plus a short-lived update-check thread when asked. On Windows, the tray checks once per second whether Studio is still running while any plugin session is connected.

**Discord worker loop:** resolve the desired activity from current state → connect if needed (backoff 1 s doubling to 60 s) → skip if identical to what Discord shows → wait if within the spacing interval or Discord's 5-per-20-s window → send → sleep until the next event or deadline (session expiry, idle timeout, pause end, retry). Privacy changes are marked urgent and skip the spacing interval (never the hard limit).

**Session selection:** most recently active (default), foreground window (matches the Studio window title against place names; Studio doesn't expose which window a plugin runs in), most recently opened, or manual. Closing one window doesn't clear the presence while another is connected.

## Studio plugin (`plugin/`)

| Module | Job |
|---|---|
| `Main.server.luau` | Starts the editor side in Edit, or playtest reporting in a play server. |
| `Modules/ScriptTracker` | `StudioService.ActiveScript`, `ScriptEditorService` open/close/change events, `ScriptDocument.SelectionChanged`. Editing = text changed in the last 2 minutes. |
| `Modules/ActivityTracker` | Script / build / command bar / generic, 0.75 s debounce, schedules the next state change. |
| `Modules/ProjectTracker` | Place name, place ID, published name. |
| `Modules/SessionManager` | One worker thread: pair, connect, send latest activity (coalesced), heartbeat, backoff. Never more than one request in flight. |
| `Modules/Privacy` | Policy from the app; plugin-side filtering. |
| `Interface/Panel` | Dock widget from a prefab (`Layout.model.json`), coloured from the Studio theme. |

Nothing is inserted into your place: the plugin only reads.

## Protocol v1

All requests: `POST`, `Content-Type: application/json`, `Host: localhost:<port> (the server also accepts 127.0.0.1 for older clients)`, `Authorization: Bearer <token>` (except health and pair).

| Endpoint | Body | Reply |
|---|---|---|
| `GET /v1/health` | – | `{app, version, protocol_min, protocol_max}` |
| `POST /v1/pair` | `{code}` | `{token}` |
| `POST /v1/session/connect` | `{protocol, plugin_version, place, activity}` | `{session_id, heartbeat_seconds, cursor_debounce_ms, sync}` |
| `POST /v1/session/activity` | `{session_id, place?, activity}` | `{sync}` |
| `POST /v1/session/heartbeat` | `{session_id}` | `{sync}` |
| `POST /v1/session/disconnect` | `{session_id}` | `{ok}` |
| `POST /v1/playtest` | `{mode: "play"\|"run"\|null, place}` | `{matched}` |
| `POST /v1/settings` | `{enabled?, privacy_mode?}` | `{sync}` |

`place = {place_name?, project_name?, place_id, game_id}`; `activity = {kind: "script"|"build"|"command_bar"|"studio", active, container?, script?: {name?, class?, path?, line?, column?, total_lines?, editing}}`; `sync = {enabled, privacy_mode, setup_complete, paused, discord_connected, policy: {send_project, send_script_names, send_script_paths, send_cursor}}`.

Errors are `{error, message}` with 400 (bad JSON / payload), 401 (not paired), 403 (origin/host/wrong code), 404 (unknown session), 409 (pairing not active / setup required), 413, 415, 426 (protocol version), 429.

New optional fields can be added within v1. Breaking changes raise `PROTOCOL_MAX`; the app keeps accepting older versions in `PROTOCOL_MIN..=PROTOCOL_MAX` and tells the user which side to update otherwise.

## Settings window

`desktop/settings` builds `StudioPresenceSettings.exe`, a separate program written with [Slint](https://slint.dev). The interface is declared in `ui/theme.slint` (colours, spacing), `ui/widgets.slint` (toggle, button, dropdown, text field, cards, the presence preview), `ui/pages.slint` (the Home dashboard and the generic settings page) and `ui/app.slint` (window, sidebar, dialogs). `src/pages.rs` lists what each page contains and binds every row to a setting or an action.

The tray app starts it when you choose *Open* and it exits when its window closes, so none of the UI toolkit stays in memory. If it's already open, the tray app just asks it to come to the front.

They talk over the same loopback server the plugin uses, on separate endpoints:

| Endpoint | Purpose |
|---|---|
| `GET /ui/v1/state` | Everything the window shows, as one JSON document (polled twice a second while the window is open). |
| `POST /ui/v1/config` | Replace the settings. Validated the same way as the settings file. |
| `POST /ui/v1/action` | Named actions: pair, pause, resume, reconnect, install the plugin, export, and so on. |

These need their own token. The tray app makes a fresh 256-bit token each time it starts and writes it, with the port, to `ui.bin` in `%LOCALAPPDATA%\StudioPresence`, protected with DPAPI for your Windows account. The plugin's token doesn't work on `/ui/` and the settings token doesn't work on the plugin's endpoints. Things that need the tray app's main thread (file dialogs, the clipboard, restarting the server) are queued and run there.
