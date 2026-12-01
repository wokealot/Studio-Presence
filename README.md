<p align="center"><img src="assets/brand/app-icon.png" width="96" alt=""></p>

<h1 align="center">Studio Presence</h1>
<p align="center">Discord Rich Presence for Roblox Studio. Like the VS Code one, but for Studio.</p>

<p align="center">
  <a href="https://github.com/wokealot/Studio-Presence/releases/latest"><b>Download for Windows</b></a>
</p>

![Studio Presence](docs/images/home.png)

```
Playing Roblox Studio
Editing CombatService.luau
148:24 | Anime RPG
01:24:36 elapsed
```

## Why use it

- **Shows what you're actually doing.** The script you're in, `line:column`, the project, how long you've been at it. Also building, playtesting and idle.
- **Light.** The part that stays running is a tray app using under 1 MB of memory and 0% CPU when idle. No Electron.
- **Private.** Nothing is shared until you turn it on. Hide project or script names, rename projects, or flip on privacy mode. Your code is never read.
- **Yours to style.** Every line is a template you can edit, or just pick a preset.
- **Works with several Studio windows** open at once.

## Install

1. Download the `setup.exe` from [Releases](https://github.com/wokealot/Studio-Presence/releases/latest) and run it. Leave **Roblox Studio plugin** ticked.
2. Restart Roblox Studio. There's now a **Studio Presence** button in the **Plugins** tab.
3. In the app press **Show code** and type the 6 digits into the Studio panel.
4. Press **Enable Rich Presence**.

Don't want an installer? Get the `portable.zip`, unzip it anywhere and use **Install plugin** inside the app.

Stuck? See the [install guide](docs/INSTALL.md).

## What gets shared

| Can be shown (all optional) | Never read or sent |
|---|---|
| Project / place name | Your code |
| Script name and type | Clipboard, command bar input |
| Cursor `line:column` | Roblox account or cookies |
| Activity and elapsed time | Discord tokens, file paths |

No telemetry. Details in [SECURITY.md](SECURITY.md).

## Build it yourself

Needs Rust and [Rojo](https://rojo.space).

```powershell
rojo build plugin/default.project.json -o plugin/build/StudioPresence.rbxm
cd desktop
cargo build --release --workspace
```

That gives you `StudioPresence.exe` (the tray app) and `StudioPresenceSettings.exe` (the settings window, made with [Slint](https://slint.dev)).

## More

[Install guide](docs/INSTALL.md) · [Security](SECURITY.md) · [Performance](docs/PERFORMANCE.md) · [Architecture](docs/ARCHITECTURE.md) · [Development](docs/DEVELOPMENT.md) · [Limitations](docs/LIMITATIONS.md)

## Credits

Settings window made with [Slint](https://slint.dev). Icons by [Lucide](https://lucide.dev). Font is [Inter](https://rsms.me/inter/). Inspired by VSCord.

[MIT](LICENSE). Not affiliated with Roblox or Discord.
