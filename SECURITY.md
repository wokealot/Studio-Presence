# Privacy & security

## What leaves your PC

Only what Discord displays: two short lines of text, up to two image names with tooltips, a start time and up to two link buttons. Exactly which details go into those lines is up to you (Presence and Privacy pages). There is no telemetry, analytics or remote logging. The updater contacts GitHub to check for releases and download updates when requested or enabled.

**Never read or sent:** script source, selected text, clipboard, command bar contents, Roblox cookies or account data, Discord tokens, passwords, machine identifiers, file paths.

The plugin does read the single line under your cursor, locally, to turn the editor's byte position into a character column. That text is never sent.

## Privacy is enforced twice

1. **In the plugin.** The app tells the plugin which details it may send. With privacy mode on (or a field hidden) the plugin leaves names, paths and cursor out of its requests entirely.
2. **In the app.** Before anything is shown on Discord, every value is filtered again. Templates are rendered *after* filtering, so typing `{script}` into a template can't reveal a hidden script name.

Privacy mode overrides every template, image, tooltip and button. Changing a privacy setting is pushed to Discord immediately (within Discord's limit of 5 updates per 20 seconds).

Project rules: `private: Commission*` shows only "Working on a private project", `hide: Client*` shows nothing at all, `Anime RPG = Project A` shows an alias, allow-list mode shares only listed projects, and unpublished places can be treated as private. Script exclusions hide matching scripts by name or path. The *View Experience* button only appears for published places shown by name, and is off by default like all buttons.

While a Studio session is connected, the tray checks whether Roblox Studio is still running so it can clear presence on exit. Process information and window titles used by the local Sessions list stay on your PC.

## The local connection

The Studio plugin talks to the app over HTTP using `localhost`; the app listens on `127.0.0.1` only (never `0.0.0.0`). Localhost isn't automatically safe, so:

- **Pairing.** The app shows a random six-digit code (OS random generator, valid 5 minutes, single use, locks after 5 wrong tries). The plugin exchanges it for a random 256-bit token. No secret is shipped inside the public plugin. The app installs a private local copy of the bundled plugin with a per-install token to connect without a code. The installed plugin file contains that token and should stay on your machine.
- **Authentication.** Every endpoint except `/v1/health` needs `Authorization: Bearer <token>`, compared in constant time.
- **Browser protection.** Requests carrying an `Origin` header are refused, the `Host` header must be `127.0.0.1` or `localhost` (blocks DNS rebinding), only `application/json` bodies are accepted (blocks simple cross-site form posts), and no CORS headers are ever sent.
- **Input limits.** 4 KB headers, 64 KB bodies, no chunked encoding, 4-second request deadline, 2-second socket timeouts, a rate limit of 60 requests with a refill of 20/s, strict JSON with unknown fields rejected, protocol version checks, and all text from the plugin is stripped of control characters and length-capped.
- **Sessions** have random IDs and expire after 45 seconds without a heartbeat.
- **Secrets at rest.** The app stores the token with Windows DPAPI (readable only by your Windows account), separate from `config.json`. Exported settings, logs and diagnostic reports never contain it. Logs contain connection events and error codes only, never project or script names.
- **Settings window.** The settings window is a separate program that talks to the tray app on the same loopback port, with its own token. That token is regenerated every time the tray app starts and stored with DPAPI, so only programs running as you can read it. It is not accepted on the plugin endpoints, and the plugin token is not accepted on the settings endpoints.

### Limits of this model

It stops web pages, other users on the PC and other machines on your network. It **cannot** stop malware already running as your Windows user: such a program could read the token from Studio's plugin settings or simply read your screen. Nothing local can defend against that, and we don't claim to.

## Reporting a vulnerability

Please report privately through GitHub: **Security → Report a vulnerability** on this repository. Include steps to reproduce. You'll get a reply within a week. Please don't open public issues for security problems.
