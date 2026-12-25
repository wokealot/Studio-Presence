# Performance

Measured on 2026-12-01. Tray app figures were re-measured for v0.2.0; the settings window section is new in v0.2.0. Numbers are only reported for what was actually measured, with how.

## Environment and honesty notes

- Built and measured on Linux (2 vCPU). The **Windows executable** was cross-compiled (MinGW) and run under **Wine 9.0**. Official releases are built by GitHub Actions with MSVC, so their size differs slightly.
- **Under Wine, Windows memory counters are not meaningful**: Wine reports 0 for private bytes, and its working set includes Wine's own libraries (~30 MB). So Windows memory figures below come from the same Rust core running natively (headless) on Linux, where memory accounting is real. The interface's extra cost on real Windows has to be measured on Windows: see *Measuring on your PC*.
- CPU under Wine was read from Linux `/proc` for the Wine process, which includes Wine's own overhead, so real Windows should be equal or lower.

## Two programs

Since v0.2.0 there are two executables. `StudioPresence.exe` is the tray app and the only thing that stays running. `StudioPresenceSettings.exe` is the settings window (Slint); it runs only while the window is open. Their numbers are reported separately below, and executable size, private memory and working set are different things, so each is labelled.

## Executable sizes (MinGW cross-build, x64)

| File | Size |
|---|---|
| `StudioPresence.exe` (tray app, includes the Studio plugin) | 815 KB |
| `StudioPresenceSettings.exe` (settings window, includes fonts and icons) | 15.4 MB |

Official releases are built with MSVC and differ a little. The settings window is large because it carries a UI toolkit, a text shaper and four font files; none of that is loaded unless the window is open.

## Tray app size by optimization level (MinGW cross-build, x64, all with `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`)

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

## Settings window

| Measurement | Where | Result |
|---|---|---|
| CPU, window open on Home with a live timer (10 s) | Linux, native, debug build | **0.3%** |
| CPU, window open on a static page (10 s) | Linux, native, debug build | **0.2%** |
| Resident memory while open | Linux, native, debug build | 57 MB (6.7 MB of it private anonymous memory) |
| Tray app starts the window, window signs in and shows live state | Wine 9.0, Windows build | works |
| CPU while open | Wine 9.0, Windows build | **not usable**: about 46% of one core even with all of the app's own timers switched off |

That last row needs a real Windows machine. Under Wine the window's main thread spins inside the toolkit's message loop whether or not the app is doing anything, and the same build of the same interface idles at 0.2% natively on Linux, so this looks like Wine's handling of the toolkit's event loop rather than the app. It has **not** been confirmed on real Windows. To check on your PC, open the window, leave it for a minute and look at `StudioPresenceSettings` in Task Manager; it should sit at 0%.

Nothing above was measured on real Windows.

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

## v0.2.7 hot-path regression measurements

Linux x86-64, Rust 1.101, release profile, in-process authenticated routing of the same script activity request (five runs of 10,000 requests; excludes TCP, Discord, and the Windows GUI). `cargo run --release --example route_bench` from `desktop/` reproduces the measurements.

| Activity report | v0.2.6 | v0.2.7 candidate |
|---|---:|---:|
| Heap allocation/reallocation calls | 19 | 6 |
| Requested allocation bytes | 683 | 447 |
| Median of run averages | 2.54 µs | 2.20 µs |

This is about 68% fewer allocation calls and 35% fewer requested bytes in this route, not a claim about overall RAM or end-to-end latency. The mock Studio regression also verifies that stationary selections perform no repeat source-line fetches and 40 cursor-only submissions don't redraw unchanged panel status while activity requests still reach the companion. No live Windows or Studio measurement was performed for these changes.
