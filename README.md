<p align="center"><img src="assets/brand/app-icon.png" width="96" alt=""></p>

<h1 align="center">Studio Presence</h1>
<p align="center">Show what you're building in Roblox Studio on your Discord profile, the way VS Code's Rich Presence does.</p>

<p align="center">
  <a href="https://github.com/wokealot/Studio-Presence/releases/latest"><b>Download for Windows</b></a> ·
  <a href="docs/INSTALL.md">Install guide</a> ·
  <a href="SECURITY.md">Privacy &amp; security</a> ·
  <a href="docs/PERFORMANCE.md">Benchmarks</a>
</p>

![Home page](docs/images/home.png)

```
Playing Roblox Studio
Editing CombatService.luau
148:24 | Anime RPG
01:24:36 elapsed
```

## Why it's nice

- **Tiny and quiet.** A ~790 KB exe (580 KB installer), under 1 MB of private memory in the background, 0% CPU when idle. No Electron, no browser engine, no runtime to install. ([measurements](docs/PERFORMANCE.md))
- **Private by default.** Nothing is shared until you finish setup and press *Enable*. Privacy mode, per-project rules, aliases and script exclusions are one click away. Your code never leaves Studio.
- **Feels like VS Code.** Script name, `line:column`, project, elapsed time, script-type icons. Every line is a template you can edit.
- **Knows what you're doing.** Editing vs. just viewing a script, building, playtesting, running a simulation, command bar, idle.
- **Handles real life.** Several Studio windows at once, Discord restarting, sleep/resume, Studio crashing.

## Install (2 minutes)

1. Download **`StudioPresence-…-setup.exe`** from [Releases](https://github.com/wokealot/Studio-Presence/releases/latest) and run it. No admin rights needed. Keep **Roblox Studio plugin** ticked. *(Prefer no installer? Grab the `-portable.exe` and use **Setup → Install plugin** inside the app.)*
2. Restart Roblox Studio. A **Studio Presence** button appears in the **Plugins** tab.
3. In the app press **Show code**, type the 6 digits into the Studio panel, press **Pair**.
4. Pick a style, choose what to share, press **Enable Rich Presence**. Done.

Full walkthrough and troubleshooting: [docs/INSTALL.md](docs/INSTALL.md).

## What's shown, and what isn't

| Can be shown (each one can be switched off) | Never read or sent |
|---|---|
| Place / project name (or an alias) | Script source, selected text |
| Script name, type, location in the hierarchy | Clipboard, command bar contents |
| Cursor `line:column`, total lines, % through | Roblox cookies, account details |
| Activity: editing, viewing, building, playtesting, idle | Discord tokens, passwords, file paths |
| Elapsed time, optional link buttons | Any telemetry or analytics (there is none) |

How the local connection is secured: [SECURITY.md](SECURITY.md).

## Templates

Each activity has its own two lines. Placeholders with no value disappear along with their separator, so you never see `nil` or `{script}`.

```
{project} {place} {script} {script_name} {script_type} {script_path} {extension}
{language} {line} {column} {total_lines} {line_percentage} {activity} {mode}
{container} {published_status}
```

Presets: **VS Code Style**, **Developer**, **Detailed**, **Minimal**, **Privacy Focused**, **Custom**. Hidden details stay hidden even if you type their placeholder.

## Building from source

Requirements: Rust (stable) and [Rojo](https://rojo.space) (or `rokit install`).

```powershell
rojo build plugin/default.project.json -o plugin/build/StudioPresence.rbxm   # bundled into the app
cd desktop
cargo build --release                # desktop/target/release/StudioPresence.exe
cargo test                           # 69 tests, no Discord or Studio needed
```

On Linux, `scripts/test-plugin.sh` runs the real plugin Luau code against the real companion and a mock Discord. More in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Docs

- [Install & troubleshooting](docs/INSTALL.md)
- [Privacy & security model](SECURITY.md)
- [Performance measurements](docs/PERFORMANCE.md)
- [Architecture & protocol](docs/ARCHITECTURE.md)
- [Development & testing](docs/DEVELOPMENT.md)
- [Publishing a release / Discord app setup](docs/PUBLISHING.md)
- [Known limitations](docs/LIMITATIONS.md)

## License

[MIT](LICENSE). Studio Presence is an unofficial community project. It is not affiliated with, endorsed by, or sponsored by Roblox Corporation or Discord Inc. Roblox and Roblox Studio are trademarks of Roblox Corporation; Discord is a trademark of Discord Inc.
