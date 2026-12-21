# Feature Design: CLI & URI Preset Control

**Status:** Implemented  
**Date:** 2026-12-21  
**Related:** [10_architecture.md](10_architecture.md), [04_design_decisions.md](04_design_decisions.md)

---

## 1. Motivation & Scope

External control deck software (e.g., Elgato Stream Deck, PhoneBox, Bitfocus Companion, AutoHotkey, PowerShell scripts) should be able to activate WinSoundDeck presets without reproducing OS-level mixer controls that Windows already handles.

### In Scope
- Activating a preset (`apply`)
- Clearing/deactivating the active preset (`clear`)
- Listing presets and querying the active preset (`list`, `status`)
- Invoking preset actions via a **separate CLI executable** (`winsounddeck-cli.exe`) and an optional **`winsounddeck://` custom URI scheme** that delegates to it

### Out of Scope (For Now)
- Per-app routing, loopback, or endpoint volume/mute control over CLI/URI
- Local HTTP/WebSocket server for two-way live button state push (can be added later on top of the same daemon handlers if needed)

---

## 2. Architecture Overview

Both the CLI and URI layers are thin, stateless frontends over the existing `audio-core` Named Pipe IPC (`\\.\pipe\winsounddeck-daemon`).

```mermaid
flowchart LR
    Deck["Control Deck / Shell<br/>(PhoneBox, Stream Deck, AHK, Terminal)"]
    URI["Windows URI Handler<br/>HKCU\...\winsounddeck<br/>(winsounddeck://preset/apply/speakers)"]
    CLI["winsounddeck-cli.exe<br/>(Console subsystem)"]
    Daemon["audio-daemon<br/>(\\.\\pipe\\winsounddeck-daemon)"]
    UI["WinSoundDeck.exe (audio-ui)<br/>Tray + Tauri WebView"]

    Deck -->|"Open URL"| URI
    URI -->|"ShellExecute --uri ..."| CLI
    Deck -->|"Run command"| CLI
    CLI -->|"IpcRequest JSON line"| Daemon
    CLI -.->|"Auto-start if not running"| Daemon
    UI <-->|"Polls status/presets (2s) + tray sync"| Daemon
```

### Why a Separate CLI Executable?
`audio-ui` uses `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so the GUI/tray app never opens a console window. On Windows, a `windows`-subsystem binary does not attach to a parent terminal's `stdout`/`stderr` cleanly when run from PowerShell or CMD.

Shipping a dedicated console-subsystem binary (e.g., `winsounddeck-cli.exe` in a new `crates/audio-cli` crate) solves this cleanly:
- Proper `stdout` / `stderr` / exit codes for scripts and `list --json`
- No interference with `Local\WinSoundDeckUI` single-instance mutex
- Reuses `audio-core::ipc::{send_ipc_request, IpcRequest, IpcResponse, DEFAULT_PIPE_NAME}` directly

*(Note: When invoked via the Windows URI handler, we should verify whether `ShellExecute` briefly flashes a console window for a console-subsystem binary; if so, the URI registry command can invoke `WinSoundDeck.exe --uri "%1"` silently or spawn `winsounddeck-cli.exe` with `CREATE_NO_WINDOW`.)*

---

## 3. CLI Surface (`winsounddeck-cli.exe`)

### Proposed Commands

```text
winsounddeck-cli preset list [--json]
winsounddeck-cli preset apply <id-or-name>
winsounddeck-cli preset clear
winsounddeck-cli preset status [--json]
winsounddeck-cli uri register
winsounddeck-cli uri unregister
winsounddeck-cli uri status [--json]
winsounddeck-cli --uri <winsounddeck://...>
```

- **Idempotency (`preset apply`):** Activating a preset that is already active must be idempotent—the daemon re-applies/reloads the preset's settings and leaves that preset active (rather than toggling it off or returning an error).

### Exit Codes
- `0` — Success (`IpcResponse::Ok`, `IpcResponse::Presets`, etc.)
- `1` — Operational error (preset not found, ambiguous name, daemon error)
- `2` — Invalid CLI arguments or malformed URI
- `3` — Daemon unreachable (if `--no-autostart` is passed or startup fails)

---

## 4. Custom URI Scheme (`winsounddeck://`)

### URI Grammar
- `winsounddeck://preset/apply/<target>`
- `winsounddeck://preset/clear`

### Escaping / Unescaping
- The URI parser **must percent-decode** `<target>` (e.g., `winsounddeck://preset/apply/My%20Speakers` → `"My Speakers"`), and normalize/trim whitespace.
- **How well do existing slugs solve this?**
  - In `crates/audio-daemon/src/handlers/presets.rs`, `unique_preset_id()` generates preset IDs by keeping only ASCII alphanumeric characters (lowercased) and collapsing other characters into `-`.
  - **Emoji-differentiated names (e.g., `"🔈 Audio"` vs `"🎧 Audio"`, or emoji-only `"🔈"` vs `"🎧"`):**
    - Emojis are stripped during slug generation, so `"🔈 Audio"` becomes `"audio"` and `"🎧 Audio"` collides and gets a numeric suffix: `"audio-2"` (emoji-only names fall back to `"preset"` and `"preset-2"`).
    - Because `preset.id` is strictly `[a-z0-9-]+`, **IDs require zero URL-escaping** and are always unique—even when two presets only differ by an emoji.
    - Meanwhile, `preset.name` preserves the full UTF-8 emojis. Percent-decoding UTF-8 bytes in the URI layer ensures emoji names (e.g. `%F0%9F%94%88` / `%F0%9F%8E%A7`) also work if passed by name, though using the ASCII slug (`audio` / `audio-2`) is cleaner in control deck URLs.
  - **Edge case:** `rename_preset()` updates `preset.name` *without* mutating `preset.id`. A user who creates `"Preset 1"` (id: `preset-1`) and renames it to `"Speakers"` will naturally expect `winsounddeck://preset/apply/Speakers` (or `speakers`) to work.

### Resolution Order (in `audio-daemon`)
When `ApplyPreset` (or a new `ApplyPresetByTarget` / updated `ApplyPreset { id }`) resolves a target string:
1. **Exact `preset.id` match** (fast path, backwards-compatible with existing UI/tray calls)
2. **Case-insensitive exact `preset.name` match** (after trimming)
   - If multiple presets share the exact same name, return an explicit error asking the user to use the unique `id`.

### Registry Registration
Register per-user under `HKCU\Software\Classes\winsounddeck` (no UAC/admin required):
- `URL Protocol` = `""`
- `shell\open\command` = `"<path-to-exe>" --uri "%1"`
- Can be registered by the installer and/or a **"Register URI Handler"** action in WinSoundDeck settings (helpful for portable builds).

---

## 5. Process Lifecycle & UI Synchronization

### Starting the Application When the CLI Is Called
Yes—and to ensure `audio-daemon` never runs orphaned without the UI/tray tool:
- **Launch `WinSoundDeck.exe --minimized`, not the bare daemon:** When `\\.\pipe\winsounddeck-daemon` is unreachable (and `--no-autostart` is not set), `winsounddeck-cli.exe` spawns `WinSoundDeck.exe --minimized` (located beside `winsounddeck-cli.exe`), which starts minimized in the system tray, launches `audio-daemon` via `ensure_daemon_running()`, and manages its lifecycle (including clean shutdown on tray **Quit**).
- The CLI polls `Ping` briefly until the daemon pipe is ready, then sends the preset command and exits.

### Suppressing Console Flash on `winsounddeck://` Invocation
To keep URI handling inside `winsounddeck-cli.exe` (separation of concerns) without flashing a console window when Windows launches it via `ShellExecute`, we use the **dedicated GUI-subsystem shim (`winsounddeck-uri.exe`)** approach:
- `winsounddeck-cli.exe` remains a standard `console` subsystem binary so interactive PowerShell / CMD calls wait for completion, print `stdout`/`stderr` cleanly, and populate `$LASTEXITCODE` without `WINDOWS_GUI` prompt quirks.
- `winsounddeck-uri.exe` (built with `#![windows_subsystem = "windows"]`) is registered under `HKCU\Software\Classes\winsounddeck\shell\open\command` and spawns sibling `winsounddeck-cli.exe --uri "%1"` with `CREATE_NO_WINDOW` (`0x0800_0000`), waits for exit, logs non-zero failures to `winsounddeck.log`, and propagates the child's exit code with zero console flash.
- `winsounddeck-cli uri register`, `uri unregister`, and `uri status [--json]` manage the per-user HKCU registration directly without requiring the daemon pipe.

---

## 6. Executable Naming Cleanup

For professionalism and clarity across Task Manager, CLI usage, and Windows settings:
- `audio-ui.exe` → `WinSoundDeck.exe`
- `audio-daemon.exe` → `winsounddeck-daemon.exe` (or keep internal; update `daemon_launch_command` in `daemon_ipc.rs`)
- New CLI crate binary → `winsounddeck-cli.exe` (or `winsounddeck.exe` if `WinSoundDeck.exe` is the GUI—note avoiding two binaries differing only by case)

---

## 7. Resolved Design Decisions

1. **Executable names:** `WinSoundDeck.exe` (GUI) + `winsounddeck-cli.exe` (CLI) + `winsounddeck-uri.exe` (GUI-subsystem URI launcher shim).
2. **URI routing:** Route `winsounddeck://` through `winsounddeck-uri.exe` -> `winsounddeck-cli.exe --uri` (not `WinSoundDeck.exe`) for clean separation of concerns, suppressing console flash with `#![windows_subsystem = "windows"]` + `CREATE_NO_WINDOW`.
3. **UI window visibility on auto-start:** Start `WinSoundDeck.exe` **minimized** to the system tray (`--minimized`) when auto-started by the CLI/URI.

---

## 8. Implementation

*(Tasks below are organized into **Approved**—grouped into commit-checkpoint phases—and **Backlog**, prioritized using the MoSCoW labels from [03_backlog.md](03_backlog.md). Only user-approved items belong in **Approved**; **Backlog** may be updated freely.)*

### Approved

#### Phase 1 — Cleanup & Foundation *(Independent Commit Checkpoint)*
- [x] **Executable naming cleanup:** Rename `audio-ui.exe` → `WinSoundDeck.exe` and `audio-daemon.exe` → `winsounddeck-daemon.exe`, and align `daemon_launch_command`, build/release scripts, and documentation.
- [x] **Tray sync (`crates/audio-ui/src/tray.rs`):** Refresh the tray menu checkmark (`✓`) whenever `active_preset_id` changes externally (via CLI/URI or main WebView), not just on tray-menu clicks.
- [x] **Preset resolution by `id` or `name` (`audio-daemon`):** Update `ApplyPreset` (in `crates/audio-daemon/src/handlers/presets.rs`) to match exact `preset.id` first, then case-insensitive exact `preset.name` (returning an explicit error on ambiguous names).

#### Phase 2 — Core CLI *(Must Have — Commit Checkpoint)*
- [x] **Separate CLI executable (`crates/audio-cli` / `winsounddeck-cli.exe`):** Implement `preset list [--json]`, `preset apply <id-or-name>`, `preset clear`, `preset status [--json]`, and `--no-autostart` over `audio-core::ipc` (`\\.\pipe\winsounddeck-daemon`).
- [x] **Tests & shell verification:** Add full unit and integration tests for CLI parsing, IPC round-trips, and preset resolution, and verify end-to-end with shell commands against a running daemon.

#### Phase 3 — Custom URI Scheme & Auto-Start UX *(Should Have — Commit Checkpoint)*
- [x] **Auto-start UI minimized on CLI/URI call:** Add `--minimized` support to `WinSoundDeck.exe` (start hidden in system tray); when the daemon pipe is unreachable, `winsounddeck-cli.exe` spawns `WinSoundDeck.exe --minimized` and polls `Ping` before sending the preset command.
- [x] **Custom URI scheme (`winsounddeck://`):** Add `--uri <winsounddeck://...>` and `uri register|unregister|status [--json]` to `winsounddeck-cli.exe` with UTF-8 percent-decoding for `winsounddeck://preset/apply/<target>` and `winsounddeck://preset/clear`, suppress console flash via GUI-subsystem `winsounddeck-uri.exe` spawning `winsounddeck-cli.exe --uri` with `CREATE_NO_WINDOW`, and register `HKCU\Software\Classes\winsounddeck`.

### Backlog
- [ ] **`Could Have` — In-app URI registration button / status:** Surface URI handler registration status and a one-click "Register `winsounddeck://` handler" button in WinSoundDeck settings (especially for portable builds).
- [ ] **`Could Have` — Localhost HTTP + WebSocket API:** Optional loopback-only REST/WS server in `audio-daemon` if two-way live button state sync is needed for Stream Deck plugins or Bitfocus Companion.
- [ ] **`Could Have` — Per-app volume/routing over CLI/URI:** Not prioritized into Phases 1–3; Windows already provides OS-level audio controls and the initial CLI/URI surface focuses on presets.

