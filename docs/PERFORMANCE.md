# Performance

Measured on 2026-12-01 for v0.1.0 (sizes updated for v0.1.1). Numbers are only reported for what was actually measured, with how.

## Environment and honesty notes

- Built and measured on Linux (2 vCPU). The **Windows executable** was cross-compiled (MinGW) and run under **Wine 9.0**. Official releases are built by GitHub Actions with MSVC, so their size differs slightly.
- **Under Wine, Windows memory counters are not meaningful**: Wine reports 0 for private bytes, and its working set includes Wine's own libraries (~30 MB). So Windows memory figures below come from the same Rust core running natively (headless) on Linux, where memory accounting is real. The interface's extra cost on real Windows has to be measured on Windows: see *Measuring on your PC*.
- CPU under Wine was read from Linux `/proc` for the Wine process, which includes Wine's own overhead, so real Windows should be equal or lower.

## Download sizes (official GitHub release, MSVC)

| File | Size |
|---|---|
| x64 portable exe (includes the Studio plugin) | ~816 KB |
| ARM64 portable exe | ~775 KB |
| x64 installer | ~585 KB |
| Studio plugin (`.rbxm`) | 20 KB |

## Executable size by optimization level (MinGW cross-build, x64, all with `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`)

| `opt-level` | Size |
|---|---|
| **`"z"` (release default)** | **868 KB** (includes the 20 KB Studio plugin) |
| `"s"` | 934 KB |
| `2` | 1,207 KB |
| `3` | 1,257 KB |

The app is idle almost all the time and does tiny amounts of work when it isn't (one JSON request per ~second at most), so speed differences between levels are not measurable in practice: request handling is ~0.3 ms end to end at `"z"`. Size wins, so the release profile uses `"z"`. The alternatives remain as `release-s`, `release-o2` and `release-o3` profiles for anyone who wants to compare.

Installer (MinGW build): 680 KB; the official MSVC installer is ~585 KB.

## Background service (core, native)

Headless build of the same core (server, sessions, privacy, templates, Discord IPC), release profile, Linux x86-64:

| Measurement | Result |
|---|---|
| Startup to accepting connections | **9 ms** |
| Private memory, idle, no Studio | **0.61 MB** |
| Private memory, Studio connected, presence live | **0.66 MB** |
| Resident set (working set equivalent) | **2.4 MB** |
| Threads | **2** (local server, Discord worker) |
| CPU over 60 s with a live presence and heartbeats | **0%** (0 scheduler ticks used) |

## Windows build under Wine

| Measurement | Result |
|---|---|
| Launch to accepting connections (includes Wine start-up) | **0.31 s** |
| CPU, tray only, Studio connected, presence live (20 s) | **0.000%** |
| CPU, settings window open on a static page (30 s) | **0.03%** |
| CPU, settings window open on Home with a ticking timer (30 s) | **0.47%** (was 1.2% before caching icons and repainting only the rows that change) |
| CPU after closing the window to the tray (30 s) | **0%** |

The settings window owns no resources while closed: fonts, the back buffer, icons and brushes are created on open and released on close. While open it repaints once per second only the rows whose text changes (elapsed time, session time); everything else repaints only when state changes.

## Latency

| Measurement | Result |
|---|---|
| Plugin connect request → session ready (native) | 8.8 ms |
| Activity update round trip, median / worst of 50 (native) | 0.27 ms / 0.50 ms |
| Same, Windows build under Wine | 1.03 ms / 1.48 ms |
| Discord handshake → first presence shown | 5 ms |
| Cursor movement → Discord | ≤ 0.75 s debounce in the plugin, then Discord updates are spaced 4 s apart (configurable 4–60 s) and never exceed Discord's 5 per 20 s |

49 cursor moves over 2.5 seconds produced 5 HTTP requests (at most one per 0.75 s), and duplicate updates are never sent to Discord.

## Measuring on your PC

With the app running (and optionally Studio connected):

```powershell
Get-Process Studio Presence | Select-Object @{n='PrivateMB';e={[math]::Round($_.PrivateMemorySize64/1MB,2)}}, @{n='WorkingSetMB';e={[math]::Round($_.WorkingSet64/1MB,2)}}, CPU, Threads
```

Or run `scripts/benchmark.ps1`, which also times startup and samples CPU with the window closed and open. Please share results in an issue: real Windows numbers are welcome.
