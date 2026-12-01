# Development and testing

## Layout

```
desktop/   Rust app (library core + Windows tray binary), tests/, examples/
desktop/settings/   the settings window (Slint): ui/*.slint, src/
plugin/    Luau plugin (Rojo project), Interface/Layout.model.json prefab
installer/ NSIS script for the per-user installer
tools/plugin-harness/  runs the plugin's Luau with mocked Studio APIs
scripts/   test-plugin.sh, mock_studio.py, mock_discord.py, benchmark.ps1, cross-build.sh
assets/    icon artwork and Discord art assets
```

## Commands

```bash
rokit install                                   # rojo and selene (pinned in rokit.toml)
mkdir -p plugin/build && rojo build plugin/default.project.json -o plugin/build/StudioPresence.rbxm
cd desktop && cargo fmt && cargo clippy --all-targets && cargo test && cargo build --release
cd plugin && selene src
scripts/test-plugin.sh                          # Linux/macOS end-to-end test
```

Build the plugin before the app so it's bundled (the app still builds without it; its Install plugin button then explains). Live plugin development: `rojo serve plugin/default.project.json` with the Rojo Studio plugin, or `rojo build ... -o %LOCALAPPDATA%\Roblox\Plugins\StudioPresence.rbxm`.

## Automated tests (all run in CI)

- **Rust, 69 tests**: template rendering and missing placeholders; privacy rules, privacy overriding templates, hidden-field leakage; Unicode names and truncation; `line:column` formatting; session switching, selection modes, expiry; timer modes and resets; idle behaviours; duplicate suppression and Discord rate limiting; invalid payloads, unknown fields, oversized and malformed HTTP, slow clients, auth, pairing lockout, browser-origin and DNS-rebinding requests, rate limiting; settings round trip, migration, corrupted files, clamping; Discord connection loss, restart and reconnection with the timer preserved, invalid application ID, manual connect; clean shutdown clearing the presence. A mock Studio client and a mock Discord IPC endpoint are in `desktop/tests/common`.
- **Plugin end-to-end** (`scripts/test-plugin.sh`): the real plugin modules (SessionManager, ActivityTracker, ScriptTracker, ProjectTracker, Trove) run in Luau with Studio APIs mocked, against the real companion and a mock Discord. Covers pairing (wrong and right code), viewing vs editing, cursor debounce, renames, privacy mode from Studio (and that no names are sent while it's on), building, deleting the open script, command bar, decay to idle states, 200 s of heartbeats, disabling/re-enabling, connection cleanup on unload, `line:column` and Unicode columns reaching Discord, and the presence clearing on unload.
- **Lint**: `cargo fmt --check`, `cargo clippy -D warnings` (Linux core, and on Windows the tray app and settings window), `selene`. (StyLua is not enforced: the house style puts a space before type colons, which StyLua removes.)

## Manual test checklist (Windows + Studio + Discord)

Run before each release.

- [ ] Fresh install with the installer, no admin prompt; plugin appears in Studio after restart.
- [ ] First launch opens Setup; nothing appears on Discord before pressing Enable.
- [ ] Pair with the code; wrong code is rejected; code expires after 5 minutes.
- [ ] Open a Script / LocalScript / ModuleScript: "Viewing …", type: "Editing …", cursor shows `line:column`, small icon matches class.
- [ ] Switch scripts, rename the open script, move it, delete it, close its tab.
- [ ] Select parts in Workspace: "Building in Workspace". Leave it: falls back to "Working in Studio", never claims building forever.
- [ ] Play (F5) and Run (F8): "Playtesting" / "Running a simulation"; stop returns to the previous state.
- [ ] Two Studio windows: presence follows the one you use; closing one keeps the other.
- [ ] Privacy mode (app, tray and Studio panel) removes names from Discord immediately.
- [ ] Project rules: alias, `private:`, `hide:`; allow-list mode; unpublished as private.
- [ ] Idle after the timeout; hide when Studio is in the background (when enabled).
- [ ] Quit Discord: tray turns amber; restart Discord: presence returns with the same elapsed time.
- [ ] Sleep and resume the PC; presence recovers.
- [ ] Kill Studio: presence clears within ~45 s.
- [ ] Change the port in both places; restart local connection.
- [ ] Start a second copy of the app: it focuses the first instead.
- [ ] Restart Explorer: tray icon comes back.
- [ ] 100%, 150%, 200% display scaling; move the window between monitors; resize small and large.
- [ ] Keyboard only: Tab through controls, Space/Enter toggles, PageUp/PageDown scrolls.
- [ ] Light theme and every accent colour.
- [ ] Export, import (doesn't turn sharing on), reset; corrupt `config.json` by hand: app recovers and keeps the old file.
- [ ] Start with Windows on/off; uninstall removes app, plugin, startup entry; optional settings removal.
- [ ] `scripts/benchmark.ps1`: record numbers in the release notes.
