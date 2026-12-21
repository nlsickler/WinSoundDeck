# Architecture & Code Paths

This document maps the workspace crate boundaries, on-disk state, and the six core runtime workflows in WinSoundDeck. Keep this file updated whenever IPC variants, daemon locks, preset enforcement, or loopback routing rules change.

---

## 1. Crate Boundaries

```mermaid
flowchart LR
    CLI["audio-cli (winsounddeck-cli.exe)"] -->|"Named Pipe JSON (\\.\pipe\winsounddeck-daemon)"| Daemon["audio-daemon (Headless Service)"]
    UI["audio-ui (Tauri + Vanilla JS)"] -->|"Named Pipe JSON (\\.\pipe\winsounddeck-daemon)"| Daemon
    Daemon -->|"Calls COM/WASAPI & PresetEngine"| Core["audio-core (Win32 / WASAPI / IPC / Preset Engine)"]
    UI -.->|"Compile-time dep (IPC types, pipe client, logging, icons)"| Core
    CLI -.->|"Compile-time dep (IPC types, pipe client)"| Core
```

| Crate | Responsibility | Key Entrypoints |
| :--- | :--- | :--- |
| **`audio-core`** | Windows Core Audio / COM / WinRT wrappers, named-pipe IPC framing & protocol types, preset engine, logging, icon extraction, single-instance guard | [`lib.rs`](../crates/audio-core/src/lib.rs), [`preset/mod.rs`](../crates/audio-core/src/preset/mod.rs), [`ipc/pipe.rs`](../crates/audio-core/src/ipc/pipe.rs) |
| **`audio-daemon`** | Headless background service owning `DaemonState`, request dispatch, debounced persistence, status merging, loopback registry, and WASAPI event watcher | [`lib.rs`](../crates/audio-daemon/src/lib.rs), [`state.rs`](../crates/audio-daemon/src/state.rs), [`watcher.rs`](../crates/audio-daemon/src/watcher.rs) |
| **`audio-ui`** | Tauri v2 desktop & tray app (`WinSoundDeck.exe`; `--daemon` in `portable` feature builds, or sidecar `winsounddeck-daemon.exe`), async IPC commands, and vanilla JS frontend | [`main.rs`](../crates/audio-ui/src/main.rs), [`commands.rs`](../crates/audio-ui/src/commands.rs), [`ui/app.js`](../crates/audio-ui/ui/app.js) |
| **`audio-cli`** | Standalone console-subsystem CLI (`winsounddeck-cli.exe`) and GUI-subsystem URI launcher (`winsounddeck-uri.exe`) for scripting, `winsounddeck://` URIs, and HKCU handler registration over Named Pipe IPC | [`main.rs`](../crates/audio-cli/src/main.rs), [`bin/winsounddeck-uri.rs`](../crates/audio-cli/src/bin/winsounddeck-uri.rs), [`cli.rs`](../crates/audio-cli/src/cli.rs), [`runner.rs`](../crates/audio-cli/src/runner.rs), [`uri.rs`](../crates/audio-cli/src/uri.rs), [`registry.rs`](../crates/audio-cli/src/registry.rs), [`autostart.rs`](../crates/audio-cli/src/autostart.rs) |

---

## 2. On-Disk Files & Transport

- **Presets config:** `%APPDATA%\winsounddeck\presets.json` (overridable via `--config <path>` on `audio-daemon`)
- **App & endpoint settings:** `app_settings.json` stored beside `presets.json` (`AppSettingsStore::path_beside_config`)
- **Logs:** `%APPDATA%\winsounddeck\logs\winsounddeck.log` (`DEBUG` in debug builds, `INFO` in release builds, overridable via `WINSOUNDDECK_LOG`)
- **IPC pipe:** `\\.\pipe\winsounddeck-daemon` (`DEFAULT_PIPE_NAME`), line-delimited JSON (`IpcRequest` / `IpcResponse`), `DEFAULT_IPC_TIMEOUT` = 3 seconds
- **Single-instance mutex:** `Local\WinSoundDeckDaemon` (`SingleInstanceGuard::acquire`)

---

## 3. Key Runtime Workflows

### Workflow 1: UI ↔ Daemon IPC & Sidecar Lifecycle

```mermaid
sequenceDiagram
    participant JS as "ui/*.js"
    participant Cmd as "audio-ui/commands.rs"
    participant Ipc as "daemon_ipc.rs / ipc/pipe.rs"
    participant Pipe as "serve_named_pipe_concurrent"
    participant Hand as "handlers::handle_request"

    JS->>Cmd: "invoke(...) via invokeAction()"
    Cmd->>Ipc: "ipc_call_async(IpcRequest)"
    Ipc->>Ipc: "tauri::async_runtime::spawn_blocking"
    Ipc->>Pipe: "send_ipc_request_with_timeout(3s)"
    Pipe->>Hand: "handle_request(&enumerator, &state, req)"
    Hand-->>Pipe: "(IpcResponse, should_shutdown)"
    Pipe-->>Ipc: "JSON line response"
    Ipc-->>Cmd: "Result<IpcResponse, String>"
    Cmd-->>JS: "Resolve or reportUiError() toast"
```

- **Sidecar launch & offline recovery:** On startup, `spawn_tray_sync_loop` calls `daemon_ipc::ensure_daemon_running()` (returning `bool`), which pings `DEFAULT_PIPE_NAME` and otherwise spawns `winsounddeck-daemon.exe` (or `WinSoundDeck.exe --daemon` when compiled with the `portable` feature) with `CREATE_NO_WINDOW`. If the daemon stops while `WinSoundDeck.exe` is open, the UI shows `#daemon-offline-banner` with a **Start Daemon** button (`start_daemon` Tauri command), pauses `pollPeaks()`, and `TrayPresetCache` clears stale tray menu presets until reconnection.
- **Non-blocking UI:** Tauri commands wrap `ipc_call` inside `tauri::async_runtime::spawn_blocking` (`ipc_call_async`) so pipe waits never block the Tauri main/UI thread.
- **Concurrent pipe server:** `serve_named_pipe_concurrent` (`crates/audio-core/src/ipc/pipe.rs`) dispatches incoming connections across worker threads so slow COM calls do not stall fast `GetPeaks` / `GetStatus` requests behind them.
- **Error surfacing & log dedup:** `ipc_call()` logs background poll transport failures (`GetStatus`, `ListPresets`, `GetPeaks`) once on online→offline transition (`WARN`), logs reconnection (`INFO`) once recovered, and logs user-initiated transport or `IpcResponse::Error` failures as `ERROR`; the frontend routes action failures through `reportUiError()` (`crates/audio-ui/ui/dom.js`) to display a toast.

---

### Workflow 2: Status Polling, Peak Metering, & Visibility Merging

```mermaid
flowchart LR
    AppJS["ui/app.js"] -->|"Fast cadence: GetPeaks"| Peaks["handlers/mod.rs::collect_peaks"]
    Peaks -->|"ep.peak_value() & s.peak_value()"| Meters["Live meter bars"]
    AppJS -->|"Status refresh: GetStatus"| Raw["status.rs::collect_raw_status"]
    Raw -->|"Filter internal exes"| Merge["status.rs::merge_daemon_state"]
    Store["AppSettingsStore (known_endpoints, allowed, loopbacks)"] --> Merge
    Merge --> Tabs["apps_tab.js / devices_tab.js / visibility_tab.js"]
```

- **Decoupled polling loops (`crates/audio-ui/ui/app.js`):**
  - `GetStatus` refreshes endpoints, sessions, defaults, active preset state, and loopbacks.
  - `GetPeaks` runs on a fast cadence for live meter bars (`collect_peaks()` in `crates/audio-daemon/src/handlers/mod.rs`), querying `ep.peak_value()` and active render `s.peak_value()`.
- **Offline & visibility merging (`crates/audio-daemon/src/status.rs`):**
  - `collect_raw_status()` enumerates live Render/Capture endpoints and active render sessions (filtering internal `WinSoundDeck.exe` / `winsounddeck-daemon.exe` / `winsounddeck-cli.exe` / `winsounddeck-uri.exe` / `winsounddeck-portable.exe` and legacy `audio-ui.exe` / `audio-daemon.exe` sessions via `is_internal_exe`).
  - `merge_daemon_state()` merges cached offline endpoints (`merge_known_offline_endpoints`) from `AppSettingsStore::known_endpoints`, applies `allowed` visibility flags (`apply_allowed_flags`), populates `last_seen` timestamps, and merges active `LoopbackRegistry` streams with persisted `secondary_outputs`.
- **Newly connected devices:** `AppSettingsStore` remembers connected endpoints (`app_settings/endpoints.rs`), defaulting newly discovered devices to allowed/visible while preserving explicit user hides.

---

### Workflow 3: Preset Activation, Snapshot/Restore, & Reactive Enforcement

```mermaid
flowchart TD
    UI["presets_bar.js (loading indicator)"] --> Handler["handlers/presets.rs::handle_apply_preset"]
    Handler --> StopLB["Stop existing LoopbackHandles (drop outside lock)"]
    StopLB --> Engine["PresetEngine::apply_preset -> apply_preset_with"]
    Engine --> Snap["Capture PresetSnapshot (defaults, endpoint & session vols, app routes)"]
    Snap --> Apply["Apply EndpointTargets (skip no-op defaults) & AppRoutes"]
    Apply --> Loopbacks["Start preset app_loopbacks"]
    Watcher["watcher.rs (SessionCreated / Debounced Device Events)"] -->|"handle_session_created / apply_preset"| Engine
```

- **Trait-backed engine (`crates/audio-core/src/preset/`):**
  - `model.rs`: Serializable `PresetConfig`, `Preset`, `EndpointTarget`, `AppVolumeRule`, `AppRouteRule`, `AppLoopbackRule`.
  - `backend.rs`: `PresetBackend`, `PresetEndpoint`, and `PresetSession` traits with `WasapiPresetBackend` wrapping `AudioEnumerator`, `PolicyClient`, and `AppPolicyClient`.
  - `engine.rs`: `apply_preset_with`, `handle_session_created_with`, and `PresetSnapshot::restore_with`.
- **Invariants:**
  - `should_apply_default_endpoint()` skips `SetDefaultEndpoint` when the OS default already matches the target, avoiding unnecessary Windows audio glitches.
  - Mid-preset endpoint/session failures log a warning (`log_warn!`) and continue to remaining targets rather than aborting the preset.
  - `PresetSnapshot::restore()` undoes OS default roles, endpoint master levels, session levels, and app routes (`set_app_endpoint_swd`).
  - `watcher.rs` re-arms `SessionNotificationGuard`s on debounced device changes (300 ms `Debouncer`) and invokes `PresetEngine::handle_session_created()` on `AudioEvent::SessionCreated` or `PresetEngine::apply_preset()` on device topology changes when an active preset is set.

---

### Workflow 4: Per-App Routing & Multi-Output Loopback Tees

```mermaid
flowchart TD
    UI["routing_actions.js / routing_row.js"] -->|"RouteApp"| Route["handlers/app_routing.rs::handle_route_app"]
    Route -->|"Console & Multimedia"| Policy["AppPolicyClient::set_app_endpoint"]
    UI -->|"StartLoopback"| StartLB["handlers/app_routing.rs::handle_start_loopback"]
    StartLB --> Tee["LoopbackTee::start (ActivateAudioInterfaceAsync + pump thread)"]
    Tee --> Reg["LoopbackRegistry (5% primary floor MIN_PRIMARY_FOR_LOOPBACK)"]
    UI -->|"SetAppOutputVolume (primary=0, finalize)"| Vol["handlers/app_volume.rs"]
    Vol -->|"select_promotion_candidate"| Promote["Promote secondary to primary & drop removed handles outside lock"]
```

- **Primary OS routing (`crates/audio-daemon/src/handlers/app_routing.rs`):**
  - `handle_route_app()` uses `AppPolicyClient` (`IAudioPolicyConfigFactory` in `crates/audio-core/src/policy.rs`) to bind a PID to a Render/Capture endpoint for `DeviceRole::Console` and `DeviceRole::Multimedia`, and persists `primary_endpoint_id` by `app_key` or PID.
- **Secondary virtual loopback (`crates/audio-core/src/loopback.rs`, `crates/audio-daemon/src/loopback_registry.rs`):**
  - `LoopbackTee::start(pid, target_ep, vol)` activates a process loopback stream via `ActivateAudioInterfaceAsync` (`VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`) and spawns a WASAPI capture/render pump thread returning a `LoopbackHandle`.
  - **5% primary floor (`MIN_PRIMARY_FOR_LOOPBACK = 0.05`):** While an audible connected loopback is active, `LoopbackRegistry` keeps the primary session volume at least 5% so Windows WASAPI loopback capture does not stall on silence mid-drag.
  - **Primary promotion:** When `SetAppOutputVolume` finalizes the primary output at `0.0` while an audible secondary loopback is active (`select_promotion_candidate`), the daemon promotes that secondary target to become the primary OS route.
  - **Lock safety:** Drained `LoopbackHandle`s are moved out of `Mutex<DaemonState>` before dropping (`drop(removed)`), because `LoopbackHandle::drop` calls `JoinHandle::join()` on the WASAPI pump thread.

---

### Workflow 5: Device/Session Discovery, Root Exe Resolution, & Persistence

```mermaid
flowchart TD
    Com["ComGuard::new() (MTA)"] --> Enum["AudioEnumerator (IMMDeviceEnumerator + BT check)"]
    Enum --> Ep["AudioEndpoint & AudioSession"]
    Ep --> Root["resolve_root_exe_name(pid) (group helper PIDs)"]
    Root --> Store["AppSettingsStore (pinned apps, allowed flags, known_endpoints)"]
    Events["AudioEvent::DeviceAdded / DeviceRemoved / DeviceStateChanged"] --> Debounce["Debouncer (300 ms coalesce)"]
    Debounce -->|"Re-arm watchers & re-apply preset"| Watcher["watcher.rs"]
```

- **COM / WASAPI safety (`crates/audio-core/src/`):**
  - Every thread touching Core Audio initializes COM MTA via `ComGuard::new()` (`com.rs`).
  - `AudioEnumerator` (`enumerator.rs`) queries `IMMDeviceEnumerator`, flags Bluetooth endpoints (`is_bluetooth_enumerator`), and activates `AudioEndpoint` (`endpoint.rs`) and `AudioSession` (`session.rs`).
- **Process grouping (`session.rs`):**
  - Child audio processes (e.g., Chromium/Electron renderers or game helpers) are grouped under `resolve_root_exe_name(pid)` so rules and pins attach to the parent application rather than ephemeral worker PIDs.
- **Persistence & debouncing (`app_settings/`, `debounce.rs`):**
  - `AppSettingsStore` persists only pinned apps (`save_persists_only_pinned_apps_and_preserves_visibility_flags`), endpoint visibility flags, and known offline endpoints.
  - `migrate_orphaned_pin` transfers pinned settings if an app's executable key changes while the old executable is gone.
  - `Debouncer` coalesces rapid `DeviceStateChanged` / `DeviceAdded` / `DeviceRemoved` bursts (300 ms window) before re-arming watchers and re-enforcing presets.

---

### Workflow 6: Diagnostics, Logging, & Failure Handling

```mermaid
flowchart LR
    Core["audio-core / audio-daemon"] -->|"log_error! / log_warn! / log_info! / log_debug!"| Log["logging.rs (%APPDATA%\\winsounddeck\\logs\\winsounddeck.log)"]
    UIipc["audio-ui/src/daemon_ipc.rs"] -->|"Transport & IPC errors"| Log
    UIipc -->|"Err(message)"| Toast["ui/dom.js::reportUiError() (toast)"]
    Settings["ui/settings_tab.js"] -->|"Report Issue"| Diag["diagnostics.rs::github_issue_url (strips local paths)"]
```

- **Structured file logging (`crates/audio-core/src/logging.rs`):**
  - `init_logging("audio-daemon" | "audio-ui")` writes timestamped `ERROR`, `WARN`, `INFO`, and `DEBUG` lines to `%APPDATA%\winsounddeck\logs\winsounddeck.log`.
- **Issue reporting (`crates/audio-ui/src/diagnostics.rs`):**
  - `github_issue_url` builds a pre-filled GitHub issue link containing the app version and OS context while stripping local filesystem paths.
- **Frontend error feedback (`crates/audio-ui/ui/dom.js`, `settings_tab.js`):**
  - Async command wrappers catch backend/IPC errors and surface actionable toast notifications without freezing sliders or controls.

---

## 4. Module Reference Index

### `crates/audio-core/src/`
- `com.rs` — `ComGuard` (MTA COM initialization & cleanup)
- `enumerator.rs` — `AudioEnumerator`, `DataFlow`, Bluetooth detection
- `endpoint.rs` — `AudioEndpoint`, `EndpointVolumeState`, `IAudioEndpointVolume`, `IAudioMeterInformation`
- `session.rs` — `AudioSession`, `resolve_root_exe_name`, `resolve_app_display_name`
- `policy.rs` — `PolicyClient` (`IPolicyConfig`), `AppPolicyClient` (`IAudioPolicyConfigFactory`), `DeviceRole`
- `loopback.rs` — `LoopbackTee`, `LoopbackHandle` (`ActivateAudioInterfaceAsync` pump)
- `events.rs` — `AudioEvent`, `DeviceNotificationGuard`, `SessionNotificationGuard`
- `preset/` — `model.rs`, `backend.rs`, `engine.rs`, `tests.rs`
- `ipc/` — `protocol.rs` (`IpcRequest`, `IpcResponse`, status DTOs), `pipe.rs` (overlapped Win32 named pipe client & concurrent server)
- `icon.rs`, `instance.rs`, `logging.rs` — PNG icon extraction, single-instance mutex, file logger

### `crates/audio-daemon/src/`
- `lib.rs` — `run_daemon()`, startup preset/app-settings hydration, pipe server loop
- `state.rs` — `DaemonState` shared across pipe workers and watcher thread
- `status.rs` — `collect_raw_status()`, `merge_daemon_state()`, `find_primary_session()`
- `watcher.rs` — `spawn_event_watcher()` (device + session notification loop)
- `debounce.rs` — `Debouncer`
- `loopback_registry.rs` — `LoopbackRegistry`, `MIN_PRIMARY_FOR_LOOPBACK`
- `handlers/` — `mod.rs` (dispatch & `collect_peaks`), `app_routing.rs`, `app_volume.rs`, `presets.rs`
- `app_settings/` — `AppSettingsStore`, `endpoints.rs` (known/allowed endpoint persistence)

### `crates/audio-ui/src/` & `crates/audio-ui/ui/`
- `main.rs`, `tray.rs`, `window_state.rs`, `windows_shell.rs`, `diagnostics.rs`
- `commands.rs`, `daemon_ipc.rs` — Tauri async command bridge & daemon launcher
- `ui/` — `app.js`, `app_utils.js`, `dom.js`, `apps_tab.js`, `devices_tab.js`, `system_tab.js`, `visibility_tab.js`, `presets_bar.js`, `routing_actions.js`, `routing_row.js`, `settings_tab.js`

### `crates/audio-cli/src/`
- `cli.rs` — Pure argument parser (`preset`, `daemon`, `uri`, `--uri`, `--no-autostart`, `--pipe`, `-h`/`--help`, `-V`/`--version`) and exit code constants
- `uri.rs` — Strict UTF-8 percent-decoder and `winsounddeck://` URI parser
- `registry.rs` — Per-user `HKCU\Software\Classes\winsounddeck` registration, query, and removal via `winreg`
- `autostart.rs` — Headless daemon launch resolution (`WINSOUNDDECK_DAEMON_EXE`, sibling `winsounddeck-daemon.exe`, `WinSoundDeck-portable.exe --daemon`, forwarding `--pipe` when non-default), `CREATE_NO_WINDOW` spawn, and `Ping`/`Pong` polling
- `runner.rs` — Output formatting (human + JSON), IPC dispatch with auto-start retry, idempotent `daemon start|stop|status` (with post-shutdown pipe-teardown wait), URI management command dispatch, and exit-code mapping (`0`/`1`/`2`/`3`)
- `main.rs` — Console entrypoint (`winsounddeck-cli.exe`)
- `bin/winsounddeck-uri.rs` — GUI-subsystem (`windows`) zero-console-flash URI shim invoking `winsounddeck-cli.exe --uri` with `CREATE_NO_WINDOW`
