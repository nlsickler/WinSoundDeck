# Design Decisions

## 1. Application Pinning & Ephemeral Unpinned State

**Date:** 2026-11-17

### Context
Users need quick access to core applications (e.g., Discord, Vivaldi) in the **Applications** tab to pre-configure output routing, volumes, and presets even before those applications open an active audio stream or launch. At the same time, tracking every transient game or one-off process permanently in `app_settings.json` would create an ever-growing, cluttered **Inactive** list.

### Decision
Implement **Application Pinning (`📌`) + In-Memory Ephemeral Unpinned State**:
- **Pinned Apps (`pinned: true`):** Persisted to `app_settings.json` across restarts. When not running, they continue to appear in **Applications → Inactive** with full support for editing primary output, secondary loopbacks, volume, and mute state; settings are automatically applied when the app next launches.
- **Unpinned Apps (`pinned: false`):** Maintained only in daemon memory (`DaemonState`) while WinSoundDeck is running. They appear in **Inactive** after their audio session closes during the current WinSoundDeck session, are **not** written to `app_settings.json` (so they disappear on WinSoundDeck restart), and can be purged on demand via the **Clear Unpinned** button in the **Inactive** section header.

### Alternative Considered
- **7-Day Recency Eviction (`last_seen` TTL) + Manual `🗑️` Removal:** Persist customized unpinned apps to `app_settings.json` with a `last_seen` timestamp so game settings survive PC reboots during an active week of play, automatically evicting entries after 7 days of inactivity (with a `🗑️` button for immediate removal).
- This remains a straightforward future enhancement if cross-reboot persistence for unpinned games becomes desirable.

---

## 2. Device Naming & Visibility (Deferring Local Aliases & Device Pinning)

**Date:** 2026-11-17

### Context
Long Windows audio endpoint names (e.g., `Speakers (HyperX Cloud II Wireless)`) and unused virtual/monitor outputs can clutter the **System** and **Applications** tabs.

### Decision
- **Device Visibility Allowlist over Device Pinning:** Unwanted devices are already filtered out via the **Device Visibility** tab (`allowed_endpoints`), making separate device pinning unnecessary.
- **Leverage Windows Device Renaming over Local Aliases:** WinSoundDeck displays Windows' `friendly_name` directly. Maintaining separate UI-only aliases in `app_settings.json` is redundant with Windows' built-in device renaming, which updates the name system-wide and flows automatically into WinSoundDeck.

### Future Options
- If we want to reduce friction later, we can add a deep link from **System** / **Device Visibility** directly into Windows Sound Settings (`ms-settings:sound-devices`), or introduce optional local UI-only aliases if users want to override the parenthetical hardware suffix that Windows preserves.

---

## 3. User-Mode Process Loopback (`LoopbackTee`) over Kernel Virtual Audio Drivers

**Date:** 2026-11-19

### Context
Supporting simultaneous multi-output routing per application (e.g., sending an app's audio to both a headset and desktop speakers with independent per-output volume sliders) requires teeing a process's audio stream to secondary endpoints.

### Decision
Use Windows' native **user-mode process loopback** (`AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS` via `ActivateAudioInterfaceAsync` on `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`, implemented in `crates/audio-core/src/loopback.rs`) combined with Windows' per-app default endpoint policy (`IAudioPolicyConfigFactory`), rather than building or bundling a kernel-mode virtual audio cable / WDM driver or a local socket loopback proxy.

### Trade-Offs & Rationale
- **No Driver Signing or Admin Install Friction:** Runs 100% in user mode, making it portable and deployable on locked-down enterprise machines without kernel driver installation, WHQL signing, or virtual sound cards cluttering Windows Sound settings.
- **Hot-Plug & Sleep Resilience:** Avoids virtual-cable buffer stalls and driver state desyncs when USB-C docks, monitors, or Bluetooth headsets sleep or reconnect.
- **Accepted Constraints:**
  - WASAPI process loopback taps the app's rendered stream *after* its primary session attenuation (`ISimpleAudioVolume`), so `audio-daemon` maintains a minimum floor on the primary session when a secondary loopback is audible and scales loopback gain by the ratio of `secondary_volume / primary_volume` (migrating the primary route to a secondary output if the primary output is unchecked).
  - Routing and loopback operate at the Windows process (`PID`) boundary rather than inside a browser's internal audio mixer.

---

## 4. External Preset Control via Separate CLI & Custom URI Scheme

**Date:** 2026-12-21

### Context
External control decks (e.g., Elgato Stream Deck, PhoneBox, Bitfocus Companion, AutoHotkey, PowerShell scripts) need to trigger, clear, and inspect WinSoundDeck presets without running a heavy background HTTP server or interfering with the GUI single-instance mutex (`Local\WinSoundDeckUI`).

### Decision
Expose preset control through **two lightweight binaries** in `crates/audio-cli` backed by the existing Named Pipe IPC (`\\.\pipe\winsounddeck-daemon`):
- **`winsounddeck-cli.exe` (console subsystem):** Handles `preset list|apply|clear|status`, `--uri <winsounddeck://...>`, and `uri register|unregister|status [--json]`. Staying a standard console binary ensures PowerShell/CMD calls wait for completion, print `stdout`/`stderr` cleanly, and return reliable exit codes (`0`/`1`/`2`/`3`).
- **`winsounddeck-uri.exe` (`#![windows_subsystem = "windows"]`):** Registered under `HKCU\Software\Classes\winsounddeck\shell\open\command` (per-user, no UAC/admin required). Spawns sibling `winsounddeck-cli.exe --uri "%1"` with `CREATE_NO_WINDOW`, preventing any console window flash on `ShellExecute` while keeping 100% of URI parsing and IPC routing inside `winsounddeck-cli.exe`.
- **Minimized UI auto-start:** When the daemon pipe is unreachable and `--no-autostart` is not set, `winsounddeck-cli.exe` spawns `WinSoundDeck.exe --minimized` (or `WinSoundDeck-portable.exe --minimized`, overridable via `WINSOUNDDECK_UI_EXE`) and polls `Ping` until `Pong` before retrying the command, ensuring `winsounddeck-daemon.exe` is never orphaned without its tray/UI host.

### Trade-Offs & Rationale
- **Clean Separation vs. Single Binary:** Shipping `winsounddeck-cli.exe` + `winsounddeck-uri.exe` avoids `AttachConsole(ATTACH_PARENT_PROCESS)` quirks in CMD/PowerShell and keeps `WinSoundDeck.exe` focused on GUI/tray responsibilities.
- **No Always-On Network Surface:** Reuses the existing local Named Pipe instead of opening a localhost HTTP/WebSocket port; a loopback REST/WS adapter can still be layered on the same daemon handlers later if two-way live button state push is needed.
