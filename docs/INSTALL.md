# Installing Studio Presence

## 1. Install the desktop app

Download from [Releases](https://github.com/wokealot/Studio-Presence/releases/latest):

| File | Use it when |
|---|---|
| `StudioPresence-X.Y.Z-windows-x64-setup.exe` | You want a normal install with a Start menu entry and uninstaller (recommended). |
| `StudioPresence-X.Y.Z-windows-x64-portable.zip` | You'd rather not install. Unzip it anywhere and keep the two exes together. |
| `StudioPresence-X.Y.Z-windows-arm64-portable.zip` | Windows on ARM. |
| `StudioPresence.rbxm` | Installing the Studio plugin by hand (it's also inside the app and installer). |
| `SHA256SUMS.txt` | Checking the downloads weren't tampered with (`Get-FileHash file.exe`). |

The installer runs **without administrator rights** and installs to `%LOCALAPPDATA%\Programs\StudioPresence`. Options:

- **Roblox Studio plugin** (on): copies the plugin to `%LOCALAPPDATA%\Roblox\Plugins`.
- **Start with Windows** (off): adds a normal per-user startup entry. You can change this later in the app.
- **Desktop shortcut** (off).

Windows SmartScreen may warn because the exe isn't code-signed yet. Choose **More info → Run anyway**, or verify the checksum first.

## 2. Install the Studio plugin

Pick one:

- **Installer**: already done if the box was ticked.
- **In the app**: Setup (or About) → **Install plugin**.
- **By hand**: drop `StudioPresence.rbxm` into `%LOCALAPPDATA%\Roblox\Plugins`.

Restart Studio. Open the **Plugins** tab and click **Studio Presence** to show the panel.

## 3. Connect

The plugin installed by Studio Presence connects automatically. If you installed the standalone plugin by hand, pair it once:

1. In **Advanced → Manual pairing**, press **Show code**. A six-digit code appears for five minutes.
2. Type it in the Studio panel and press **Pair**.

Pairing happens once per PC. Each Studio window connects on its own after that.

## 4. Choose what to share and enable it

Pick a preset, decide what's visible, press **Enable Rich Presence**. Until you do, nothing reaches Discord.

## Everyday use

- **Tray icon** (right-click): enable/disable, pause for 15 min / 1 h / until resumed, privacy mode, choose a Studio window, start with Windows, exit.
- **Tray dot colours**: green = live, grey = waiting for Studio, amber = waiting for Discord, blue = paused/off, red = needs attention.
- Closing the window keeps the app in the tray (turn off in General). **Exit** from the tray clears your presence.

## Updates

In **Settings → General**, choose **Check now** and **Update and restart**. Turn on **Install updates automatically** to check and apply updates at startup. Restart Roblox Studio to pick up the updated plugin.

## Troubleshooting

| Symptom | Fix |
|---|---|
| Studio panel says **Offline** | Is the app running (tray icon)? Do both sides use the same port (General → Local port, and the Port box in Studio)? |
| Studio asks to allow `127.0.0.1` | Allow it. That's the app on your own PC. (Only happens with the Creator Store copy; the bundled plugin doesn't ask.) |
| **Not paired** after it worked before | Pairing was reset in the app. Press Show code and pair again. |
| Discord shows nothing | Discord desktop app must be running (not the browser). Settings → Activity Privacy → *Share my activity* must be on. Check the app isn't paused or in a hidden project rule. |
| **Port already in use** | Another program has 47821. Pick another port in General → Local port → Restart, and enter it in Studio. |
| Plugin button missing | Restart Studio after installing. Make sure the file is in `%LOCALAPPDATA%\Roblox\Plugins`. |
| Something else | Advanced → **Copy diagnostic report** (contains no names or secrets) and [open an issue](https://github.com/wokealot/Studio-Presence/issues). |

## Uninstalling

Windows Settings → Apps → Studio Presence → Uninstall. It removes the app, the Studio plugin, shortcuts and the startup entry. Tick **Settings and pairing** to delete your settings too. Portable users: delete the exe, `%APPDATA%\StudioPresence`, `%LOCALAPPDATA%\StudioPresence` and the plugin file.
