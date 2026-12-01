# Changelog

All notable changes are listed here. The project follows [Semantic Versioning](https://semver.org).

## 0.1.1

- The Discord connection card shows the official Discord logo on its brand colour (#5865F2).
- The sidebar title fits the new "Studio Presence" name.
- Release builds are published automatically when the version changes.

## 0.1.0

First public release.

- Discord Rich Presence for Roblox Studio: editing vs viewing scripts with `line:column`, building, playtesting, running simulations, command bar, idle.
- Template system with 16 placeholders, per-activity templates and six presets; unavailable fields vanish cleanly.
- Privacy: privacy mode, pause for a while, per-field visibility, project aliases and rules, allow/block lists, unpublished-as-private, script exclusions. Enforced in the plugin and again in the app.
- Secure local pairing (six-digit code → 256-bit token stored with DPAPI), strict loopback API.
- Multiple Studio windows with automatic, foreground, most recent or manual selection.
- Native Windows app (868 KB) with tray menu, status icons, dark/light themes, accents, DPI awareness and keyboard navigation; Studio plugin bundled and installable in one click.
- Per-user installer (no admin) with optional plugin install and startup entry.
