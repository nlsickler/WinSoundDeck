# Feature Design: CLI & URI Preset Control

**Status:** Implemented (Archived)  
**Date:** 2026-12-21  
**Shipped:** `v2.0.0` (commits `5685764`, `850cc41`, `a5a505f`, `8d4e40f`, `278e1db`)  
**Related:** [10_architecture.md](10_architecture.md), [04_design_decisions.md](04_design_decisions.md), [02_development_guidelines.md](02_development_guidelines.md)

---

## 1. Motivation & Scope

`winsounddeck-daemon.exe` is the core application owning audio state, WASAPI routing, `PresetEngine`, and loopbacks. Both `WinSoundDeck.exe` (GUI/tray) and `winsounddeck-cli.exe` (CLI) act as **independent, parallel peer clients** of the daemon over its Named Pipe (`\\.\pipe\winsounddeck-daemon`).

For the `v2.0.0` CLI/URI surface, external control deck software (e.g., Elgato Stream Deck, PhoneBox, Bitfocus Companion, AutoHotkey, PowerShell scripts) can activate WinSoundDeck presets and manage the daemon lifecycle directly—bypassing the GUI entirely when desired.

### Delivered Scope (`v2.0.0`)
- Activating a preset (`apply`), clearing the active preset (`clear`), and listing/querying presets (`list`, `status`)
- Starting, stopping, and checking `winsounddeck-daemon.exe` directly from the CLI (`daemon start`, `daemon stop`, `daemon status [--json]`) without requiring `WinSoundDeck.exe` to run
- Graceful GUI offline state (`#daemon-offline-banner` warning + **Start Daemon** button) if the daemon is stopped out from under `WinSoundDeck.exe`
- Invoking preset actions via a **separate CLI executable** (`winsounddeck-cli.exe`) and a **`winsounddeck://` custom URI scheme** (via the thin GUI-subsystem delegate `winsounddeck-uri.exe`)
- Executable naming cleanup (`WinSoundDeck.exe`, `winsounddeck-daemon.exe`, `winsounddeck-cli.exe`, `winsounddeck-uri.exe`) and automatic tray preset checkmark synchronization

---

## 2. Architecture Overview

Both the CLI and URI layers are thin, stateless frontends over the existing `audio-core` Named Pipe IPC (`\\.\pipe\winsounddeck-daemon`).

```mermaid
flowchart LR
    Deck["Control Deck / Shell<br/>(PhoneBox, Stream Deck, AHK, Terminal)"]
    URI["Windows URI Handler<br/>HKCU\Software\Classes\winsounddeck<br/>(winsounddeck://preset/apply/speakers)"]
    Shim["winsounddeck-uri.exe<br/>(GUI subsystem delegate, CREATE_NO_WINDOW)"]
    CLI["winsounddeck-cli.exe<br/>(Console subsystem, Parallel CLI Client)"]
    Daemon["winsounddeck-daemon.exe<br/>Core Service (\\.\pipe\winsounddeck-daemon)"]
    UI["WinSoundDeck.exe (audio-ui)<br/>Parallel GUI / Tray Client"]

    Deck -->|"Open URL"| URI
    URI -->|"ShellExecute"| Shim
    Shim -->|"--uri ..."| CLI
    Deck -->|"Run command"| CLI
    CLI -->|"IpcRequest JSON line"| Daemon
    CLI -.->|"daemon start / stop / status + headless auto-start"| Daemon
    UI <-->|"Polls status/presets (2s) + TrayPresetCache<br/>(Offline warning + Start Daemon button if stopped)"| Daemon
```

### Why Separate `winsounddeck-cli.exe` and `winsounddeck-uri.exe`?
- `WinSoundDeck.exe` uses `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so the GUI/tray app never opens a console window.
- `winsounddeck-cli.exe` (`crates/audio-cli`) stays a standard **console-subsystem** binary so PowerShell and CMD wait for completion, print `stdout`/`stderr` cleanly, and populate `$LASTEXITCODE` / `%ERRORLEVEL%` reliably—with zero interference with the GUI's `Local\WinSoundDeckUI` single-instance mutex.
- `winsounddeck-uri.exe` (`crates/audio-cli/src/bin/winsounddeck-uri.rs`) uses `#![windows_subsystem = "windows"]` strictly as a thin delegate: it spawns sibling `winsounddeck-cli.exe --uri <uri>` with `CREATE_NO_WINDOW`, captures `stderr` via `Command::output()`, logs any non-zero failure reason to `winsounddeck.log`, and propagates the child's exit code with **zero console window flash**.

---

## 3. CLI Surface (`winsounddeck-cli.exe`)

```text
winsounddeck-cli preset list [--json]
winsounddeck-cli preset apply <id-or-name>
winsounddeck-cli preset clear
winsounddeck-cli preset status [--json]
winsounddeck-cli daemon start
winsounddeck-cli daemon stop
winsounddeck-cli daemon status [--json]
winsounddeck-cli uri register
winsounddeck-cli uri unregister
winsounddeck-cli uri status [--json]
winsounddeck-cli --uri <winsounddeck://...>
```

**Global Options:**
- `--no-autostart` — Do not auto-start `winsounddeck-daemon.exe` when unreachable (returns exit `3`)
- `--pipe <pipe_name>` — Override the daemon named pipe path (`\\.\pipe\winsounddeck-daemon`)
- `-h, --help` / `-V, --version` — Print usage or version and exit `0`

**Idempotency (`doc/02_development_guidelines.md`):**
- `preset apply`: Activating an already-active preset re-applies/reloads its settings, preserves `pre_preset_snapshot`, and leaves that preset active (exit `0`).
- `daemon start`: Exits `0` immediately if the daemon is already running.
- `daemon stop`: Sends `IpcRequest::Shutdown`, polls until pipe teardown (up to 1 s), and exits `0` immediately if already stopped (never triggers auto-start).
- `uri register` / `uri unregister`: Safe and idempotent when already registered or already absent.

### Exit Codes
- `0` — Success (`IpcResponse::Ok`, `IpcResponse::Presets`, `--help`, `--version`, idempotent `daemon start`/`stop`, `daemon status`, `uri` commands)
- `1` — Operational error (preset not found, ambiguous name, daemon error, registry failure)
- `2` — Invalid CLI arguments or malformed URI
- `3` — Daemon unreachable (when `--no-autostart` is set or auto-start fails/times out)

---

## 4. Custom URI Scheme (`winsounddeck://`)

### URI Grammar
- `winsounddeck://preset/apply/<target>` (optional trailing `/` allowed)
- `winsounddeck://preset/clear` (optional trailing `/` allowed)

Scheme and action segments are matched case-insensitively. Query strings (`?`), fragments (`#`), empty targets, and extra path segments are rejected with exit code `2`.

### Escaping / Unescaping & Emoji Presets
- `percent_decode` (`crates/audio-cli/src/uri.rs`) strictly decodes `%XX` hex pairs and validates UTF-8, handling ASCII slugs, spaces (`My%20Speakers`), percent-encoded UTF-8 emojis (`%F0%9F%94%88%20Desk` → `"🔈 Desk"`, `%F0%9F%8E%A7%20Desk` → `"🎧 Desk"`), and raw UTF-8 emojis.
- `unique_preset_id()` (`crates/audio-daemon/src/handlers/presets.rs`) keeps only ASCII alphanumeric characters (lowercased) collapsed with `-`, so emoji-differentiated presets still receive distinct URL-safe slugs (e.g., `only` and `only-2` for `"Only"` vs `"🔊 Only"`).
- `rename_preset()` updates `preset.name` without mutating `preset.id`, so target resolution handles both.

### Resolution Order (`audio-daemon`)
`resolve_preset()` (`crates/audio-daemon/src/handlers/presets.rs`):
1. Trim input (reject empty strings).
2. **Exact `preset.id` match** (fast path, backwards-compatible with UI/tray calls).
3. **Unicode case-insensitive exact `preset.name` match** (`.to_lowercase()`).
   - If multiple presets share the same name, return an explicit error listing conflicting IDs.
4. Store the canonical `preset.id` (not the raw input name) in `active_preset_id`.

### Registry Registration (`HKCU\Software\Classes\winsounddeck`)
Managed per-user (no UAC/admin required) via `winreg` (`crates/audio-cli/src/registry.rs`):
- `""` = `"URL:WinSoundDeck Protocol"`
- `"URL Protocol"` = `""`
- `shell\open\command` `""` = `"<dir>\winsounddeck-uri.exe" "%1"` (falls back to `"<cli_exe>" --uri "%1"` if the shim is absent)
- NSIS installer hooks (`crates/audio-ui/nsis-hooks.nsh`): `NSIS_HOOK_POSTINSTALL` runs `"$INSTDIR\winsounddeck-cli.exe" uri register`; `NSIS_HOOK_PREUNINSTALL` removes `HKCU\Software\Classes\winsounddeck`.

---

## 5. Process Lifecycle & Peer Client Resilience

### Headless Daemon Auto-Start (`crates/audio-cli/src/autostart.rs`)
- Launch resolution order (appending `--pipe <pipe_name>` when non-default):
  1. `WINSOUNDDECK_DAEMON_EXE` environment variable override (used for isolated testing)
  2. Sibling `winsounddeck-daemon.exe` beside `winsounddeck-cli.exe`
  3. Sibling `WinSoundDeck-portable.exe` with `--daemon`
- Spawns with `CREATE_NO_WINDOW` and `Stdio::null()`, wrapped in `audio_core::ipc::with_non_inheritable_stdio()` so redirected parent stdio handles are never inherited by the detached daemon (preventing caller `Command::output()` / PowerShell hangs).
- Polls `IpcRequest::Ping` every `100 ms` up to `5 s` until `IpcResponse::Pong`, then retries the original command.

### GUI Resilience, Tray Sync, & `--minimized`
- **Offline banner & recovery:** When `winsounddeck-daemon.exe` stops while `WinSoundDeck.exe` is running, `app.js` displays `#daemon-offline-banner` with a **Start Daemon** button (`start_daemon` Tauri command → `ensure_daemon_running()` + tray refresh) and pauses the 75 ms `pollPeaks()` loop.
- **Log deduplication:** `DAEMON_OFFLINE_LOGGED` in `crates/audio-ui/src/daemon_ipc.rs` logs a single `WARN` on online→offline poll transitions, suppresses repeated polling failures, logs `INFO` on reconnection, and keeps `ERROR` logging for user-initiated actions.
- **Tray sync:** `TrayPresetCache` (`crates/audio-ui/src/tray.rs`) polls `ListPresets` every `2 s` and rebuilds the tray menu only when the active preset or preset list actually changes (clearing stale presets while the daemon is offline).
- **Tray `Quit`:** Continues shutting down `winsounddeck-daemon.exe` via `IpcRequest::Shutdown` for clean desktop teardown.
- **`--minimized` startup:** `tauri.conf.json` sets `"visible": false`; `WinSoundDeck.exe --minimized` skips `show_main_window()` and launches directly into the system tray.

---

## 6. Executable Naming

- `WinSoundDeck.exe` — Tauri desktop GUI & system tray client (crate `audio-ui`)
- `winsounddeck-daemon.exe` — Headless Core Audio daemon (crate `audio-daemon`, also embedded in `--features portable`)
- `winsounddeck-cli.exe` — Console-subsystem CLI client (crate `audio-cli`)
- `winsounddeck-uri.exe` — GUI-subsystem URI launcher shim (crate `audio-cli`)

Internal session filtering in `crates/audio-daemon/src/status.rs` (`is_internal_exe`) covers all four new names plus legacy `audio-ui.exe` and `audio-daemon.exe`. `NSIS_HOOK_PREINSTALL` terminates both new and legacy processes for clean upgrades from `v1.x`.

---

## 7. Resolved Design Decisions

1. **Executable names:** `WinSoundDeck.exe` (GUI), `winsounddeck-daemon.exe` (daemon), `winsounddeck-cli.exe` (CLI), and `winsounddeck-uri.exe` (GUI-subsystem URI launcher shim).
2. **URI routing:** Keep `winsounddeck-uri.exe` as a thin delegate (`CREATE_NO_WINDOW` → `winsounddeck-cli.exe --uri "%1"`) with zero URI coupling in `WinSoundDeck.exe`.
3. **Daemon vs. Client lifecycle:** Treat `winsounddeck-daemon.exe` as the standalone core service and `WinSoundDeck.exe` / `winsounddeck-cli.exe` as parallel peer clients. The CLI manages and auto-starts the daemon headlessly; Tray **Quit** in the GUI continues shutting down the daemon cleanly.

---

## 8. Deferred Enhancements & Verification

- **System test:** [scripts/system_tests/21_system_test_cli.py](../scripts/system_tests/21_system_test_cli.py) (`22/22` passed on `v2.0.0`).
- **Closed tracking issues:** [#9](https://github.com/nlsickler/WinSoundDeck/issues/9) (`--minimized`), [#11](https://github.com/nlsickler/WinSoundDeck/issues/11) (CLI / Stream Deck triggering).
- **Deferred backlog (tracked in [GitHub Issues](https://github.com/nlsickler/WinSoundDeck/issues)):**
  - [#22](https://github.com/nlsickler/WinSoundDeck/issues/22) (`Should Have`) — Full Named Pipe compatibility in CLI
  - [#23](https://github.com/nlsickler/WinSoundDeck/issues/23) (`Could Have`) — Configurable Tray `Quit` daemon behavior in Advanced Settings
  - [#24](https://github.com/nlsickler/WinSoundDeck/issues/24) (`Could Have`) — In-app URI registration status and button
  - [#25](https://github.com/nlsickler/WinSoundDeck/issues/25) (`Could Have`) — Localhost HTTP + WebSocket API for two-way state sync
