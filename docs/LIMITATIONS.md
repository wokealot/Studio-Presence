# Known limitations

- **Windows only** for the desktop app (Windows 10 and 11, x64 and ARM64). The core and the settings window build on Linux for development, but there's no tray there.
- **Which Studio window is in front** can't be read from a plugin. "Foreground" session mode matches the Studio window title against place names, and falls back to the most recently active session when titles are ambiguous.
- **Animation, terrain, UI design, VFX** aren't reported reliably by public Studio APIs, so they aren't auto-detected. Pick them under Presence → *Activity when not scripting*.
- **Building** is inferred from selecting non-script objects and recorded edits; it fades to "Working in Studio" 3 minutes after the last such action.
- **Editing vs viewing**: editing means the open script's text changed in the last 2 minutes.
- **Cursor column**: Roblox doesn't document whether `ScriptDocument` positions are bytes or characters. The plugin converts byte positions to characters; if Roblox reports characters, columns after non-ASCII text on the same line can be off by a little.
- **Playtests** are matched to their editing window by place ID (or name for unpublished places). Two windows of the same place both count as that place.
- **Discord** shows at most two buttons, never to yourself; changes are rate-limited by Discord to 5 per 20 seconds; "Playing Roblox Studio" uses the Discord application's name.
- **Idle detection** uses Studio activity plus, optionally, the Windows "time since last input" counter while Studio is focused. No input is hooked or recorded.
- **Local security** can't protect against malware already running as your Windows user (see SECURITY.md).
- **Not code-signed yet**, so SmartScreen may warn on first run.
- **Measured on Wine, not Windows**: see PERFORMANCE.md for what was and wasn't measured.
