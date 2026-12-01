# Publishing

## Discord application (done once, by the maintainer)

Every user shares one Discord application. Its ID is built into the app (`desktop/src/brand.rs`, or set `STUDIOPRESENCE_DISCORD_APP_ID` when building). This repository's builds use application `1577262306780389426`.

To use your own (forks):

1. <https://discord.com/developers/applications> → **New Application**. Its name is what Discord shows after "Playing", e.g. **Roblox Studio**. Make sure you're allowed to use that name and imagery under Discord's and the trademark owner's terms.
2. Copy the **Application ID** into `DISCORD_APPLICATION_ID` in `brand.rs`.
3. **Rich Presence → Art Assets**: upload images (512×512 or larger) with exactly these keys:

Since v0.2.1 the images are not uploaded to Discord at all: the app sends links to `assets/discord/<name>.png` on the `main` branch of this repository and Discord fetches them. To change an image, replace the file there. The names are listed below.

| Key | Used for |
|---|---|
| `studio` | Large image (default). `assets/discord/studio.png` is ready to upload. |
| `luau` | Language |
| `script`, `localscript`, `modulescript` | Script class (small image) |
| `building`, `playtesting`, `idle` | Activities |
| `private` | Private projects |

Missing assets just show no image; the large image falls back to `studio`. Asset changes take a few minutes to appear and need no app update.

## Releasing the desktop app

1. Update `version` in `desktop/Cargo.toml`, `Version` in `plugin/src/Config.luau`, and add a `## X.Y.Z` section to `CHANGELOG.md`.
2. Run the manual checklist in `docs/DEVELOPMENT.md`.
3. Push to `main`. When the version in `desktop/Cargo.toml` has no release yet, the **Release** workflow creates the `vX.Y.Z` tag and release itself. (Pushing a tag or running the workflow by hand also works.)
4. The **Release** workflow builds the plugin and the app with MSVC for x64 and ARM64, builds the installer, writes `SHA256SUMS.txt` and publishes a GitHub Release with the changelog section as notes.

Code signing (optional, later): sign `StudioPresence.exe` and the installer with `signtool sign /fd SHA256 /tr <timestamp-url> /td SHA256 ...` in the Package step, using a certificate stored as a repository secret. Signing removes the SmartScreen warning over time.

Updates: the app only checks `api.github.com/repos/<owner>/<repo>/releases/latest` (when asked, or on start if enabled) and offers to open the release page. It never downloads or runs anything.

## Publishing the plugin on the Creator Store (optional)

The installer and the app already install the plugin locally, so this is only for people who want it from the store.

1. Build: `rojo build plugin/default.project.json -o plugin/build/StudioPresence.rbxm`.
2. Upload `assets/brand/plugin-toolbar.png` as an image (Creator Dashboard → Development Items → Decals), copy its asset ID into `ToolbarIcon = "rbxassetid://<id>"` in `plugin/src/Config.luau`, rebuild.
3. In Studio, drag `StudioPresence.rbxm` into the Explorer (e.g. ServerStorage), right-click it → **Save as Local Plugin** to test, then **Publish as Plugin…**. Fill in title, description (say it needs the free desktop app and link to Releases), and the icon. Choose Free and Public.
4. Put the store URL into `PLUGIN_STORE_URL` in `desktop/src/brand.rs` and remove the model from your place.
5. Users of the store version will see Studio's HTTP permission prompt for `127.0.0.1` once; the bundled local copy doesn't. Don't install both, or each Studio window connects twice.

Renaming the project: change `desktop/src/brand.rs`, `plugin/src/Config.luau`, the `!define APP` in `installer/StudioPresence.nsi`, and the repository name.
