# WinSoundDeck — User Manual

Welcome to **WinSoundDeck**, a lightweight Windows 10 & 11 audio router, per-application multi-output mixer, and preset manager.

---

## 1. Getting Started & System Tray

WinSoundDeck is available in two formats from **GitHub Releases**:

- **Portable (`WinSoundDeck-portable.exe`):** A single self-contained executable you can run from any folder without installing.
- **Windows Installer (`WinSoundDeck_*_x64-setup.exe`):** Standard installer with Start Menu integration, automatic `winsounddeck://` URI handler registration, and clean upgrade/uninstall support (bundles `WinSoundDeck.exe`, `winsounddeck-daemon.exe`, `winsounddeck-cli.exe`, and `winsounddeck-uri.exe`).
- **Standalone CLI (`winsounddeck-cli.exe`):** Lightweight command-line client for scripting and control deck automation (see [Section 9: CLI & Automation](#9-cli--automation)).

### System Tray & Startup Behavior
- Closing the window (`✕`) minimizes WinSoundDeck to the **System Tray** so your audio routing and hot-plug presets keep running in the background.
- Launch `WinSoundDeck.exe --minimized` to start directly in the System Tray with no main window shown.
- **Left-click** the tray icon to reopen the window.
- **Right-click** the tray icon to **Open WinSoundDeck**, switch **Presets** directly (the `✓` checkmark automatically stays synced with changes made from the main window, CLI, or `winsounddeck://` URIs), or **Quit** (which cleanly shuts down `winsounddeck-daemon.exe`).
- If `winsounddeck-daemon.exe` is stopped while `WinSoundDeck.exe` is open (for example, via `winsounddeck-cli daemon stop`), an **Audio daemon is stopped** warning banner appears with a **Start Daemon** button to restart it on demand.

---

## 2. Presets Bar

The **Presets** bar sits at the top of the window and lets you switch entire audio setups in one click:

- **Apply a Preset:** Click any preset pill to apply its saved hardware volumes, mute states, Windows **Default** / **Communications** roles, and per-app routes/mirrors.
- **Clear Active Preset:** Click the highlighted (active) preset pill again to deactivate it and restore your previous hardware volumes and OS defaults.
- **Save Current Setup (`💾`):** Click `💾`, enter a name (e.g., `Headset`, `Desk`, `Living Room TV`), and confirm (`✅`) to snapshot your current device states, OS roles, and pinned app routes.
- **Delete a Preset (`🗑️`):** Select a preset and click `🗑️` (then `✅` to confirm) to remove it.

---

## 3. Apps Tab

The **Apps** tab organizes audio by application, giving you fine-grained routing and volume control for every program.

<p align="center">
  <img src="images/apps-tab.png" alt="WinSoundDeck Apps Tab" width="400" />
</p>

### App Card Controls
- **State Badge:** Shows whether the app is **Playing** (green), **Idle** (amber — running, not currently playing audio), or **Offline** (slate — not running).
- **PID / Multi-PID Badge:** Shows the active process ID, or `N PIDs ▸` for multi-process apps (click `N PIDs ▸` to expand and control individual processes).
- **Output Count (`1 out(s)` / `Muted`):** Shows how many output devices the app is currently routed to.
- **Pin (`📌`):** Pinned apps remember their primary output, mirrored outputs, volumes, and mute state across restarts and appear in **Offline** when closed. Unpinned apps stay in memory only until cleared or exited.
- **Mute (`🔉` / `🔇`):** Mutes or unmutes the application across Windows (and automatically deselects it in the **Devices** tab).

### Routing & Multi-Output Mirroring
Expand an app card to view available output devices (ordered **Default → Comms → Alphabetical**):
- **Primary Output (`P`):** Check a device to route the app's primary Windows audio stream to it.
- **Mirror to Additional Devices:** Check a *second* (or third) device to mirror the app's audio simultaneously with its own independent volume slider.
  > **Note:** Primary output routes are applied directly in Windows, whereas secondary **multi-output mirroring** runs inside WinSoundDeck's background service—so WinSoundDeck must remain running (minimized to the system tray) for mirrored outputs to stay active.
- **Change Primary Output:** **Right-click** any output row inside an app card and select **⭐ Set as Primary Output** (already-primary rows display `✓ Primary Output`).

---

## 4. Devices Tab

The **Devices** tab flips the view—organizing your mixer by **output device** with compact vertical faders for fast, high-density control.

<p align="center">
  <img src="images/devices-tab.png" alt="WinSoundDeck Devices Tab" width="400" />
</p>

### Device Card Header
- Devices are ordered **Default → Comms → Alphabetical**.
- **`N apps` Badge:** Shows how many unmuted apps are currently playing to that device.
- **Mute (`🔊` / `🔇`):** Mutes or unmutes the hardware device.
- **Default / Comms:** One-click buttons to set the device as Windows **Default** (`Multimedia` & `Console`) or **Communications** default.

### Vertical Fader Strips
- **Left-to-right order:** **Playing** → **Idle** → **Offline** (controlled via the floating **Filters** button).
- **Click Icon or App Name:** Toggles whether that app is routed/mirrored (or muted/unmuted) on that device. Dimmed strips are inactive/deselected.
- **Drag Fader:** Adjusts that app's volume on that specific device, with a live bottom-to-top peak meter inside the track.
- **Right-Click Menu:** Right-click any strip to **📌 Pin App** / **Unpin App** or **⭐ Set as Primary Output**.

---

## 5. Sys (System) Tab

The **Sys** tab gives you direct hardware control over all enabled **Outputs** and **Inputs (Microphones)**.

<p align="center">
  <img src="images/sys-tab.png" alt="WinSoundDeck Sys Tab" width="400" />
</p>

- **Mute (`🔊` / `🔇`) & Volume Slider:** Controls hardware endpoint volume and mute state with live in-track peak meters.
- **Default / Comms:** Assigns Windows Default and Communications Default for both playback devices and microphones.
- **Right-Click `👁️ Hide`:** Right-click any device card in **Sys** and choose **👁️ Hide** to remove it from **Apps**, **Devices**, and **Sys** (you can re-enable it anytime in **I/O Vis.**).

---

## 6. I/O Vis. (Device Visibility) Tab

Windows PCs often accumulate unused audio endpoints (HDMI monitor speakers, VR headsets, old Bluetooth profiles). **I/O Vis.** keeps your mixer clutter-free.

<p align="center">
  <img src="images/io-visibility-tab.png" alt="WinSoundDeck I/O Visibility Tab" width="400" />
</p>

- **Outputs / Inputs Subtabs:** Switch between playback and capture devices.
- **Sort Order:** Devices are sorted **Visible (enabled) → Connected → Alphabetical**.
- **Visibility Toggle (`👁️`):** Click the eye icon to show or hide a device in **Apps**, **Devices**, and **Sys**.
- **Offline Device History & Cleanup:** Expand any offline device (`▸`) to inspect its endpoint ID and choose:
  - **Open Bluetooth Settings:** Jumps straight to Windows Bluetooth settings for paired Bluetooth devices.
  - **Forget:** Removes the remembered offline entry from WinSoundDeck's history.
  - **Uninstall from Windows:** Removes orphaned PnP audio devices from Windows Device Manager (prompts for UAC administrator approval).

---

## 7. Floating Filters Menu

Click the **filter button** in the bottom-right corner to open contextual filters for the tab you're currently viewing (a dot on the icon indicates active filters):

- **Idle Apps:** Include running apps that aren't currently playing audio (remembered across restarts).
- **Offline Apps:** Include closed apps that are pinned or still in session memory (remembered across restarts).
- **Disconnected Devices:** Temporarily show allowed offline devices in **Apps**, **Devices**, and **Sys** for pre-configuring routes or presets.
- **Clear Unpinned:** Removes non-pinned offline apps from the list immediately.

---

## 8. App Settings (`⚙️`) Tab

<p align="center">
  <img src="images/settings-tab.png" alt="WinSoundDeck App Settings Tab" width="400" />
</p>

- **Launch at Windows login:** Automatically starts WinSoundDeck when you sign in to Windows (`HKCU\...\Run`).
- **Advanced → Force Refresh:** Manually re-queries all Windows audio devices, sessions, and presets.
- **Advanced → Developer Tools (`Inspect`):** Opens the WebView inspector to view console logs or debug UI state (standard browser right-click menus are disabled elsewhere in the app).

---

## 9. CLI & Automation

WinSoundDeck includes a standalone CLI (`winsounddeck-cli.exe`) and a custom `winsounddeck://` URI handler so you can trigger presets and manage the background audio service from **Elgato Stream Deck**, **PhoneBox**, **Bitfocus Companion**, **AutoHotkey**, PowerShell, or batch scripts—without needing to keep the GUI window open.

> **Architecture note:** `winsounddeck-daemon.exe` runs as an independent background service. When you run a preset command via the CLI or URI handler while WinSoundDeck is closed, `winsounddeck-cli.exe` automatically starts `winsounddeck-daemon.exe` headlessly (unless `--no-autostart` is passed).

### CLI Commands (`winsounddeck-cli.exe`)

| Command | Description |
| :--- | :--- |
| `winsounddeck-cli preset list [--json]` | List all configured presets and which one is active. |
| `winsounddeck-cli preset apply <id-or-name>` | Apply a preset by exact ID slug or case-insensitive display name. |
| `winsounddeck-cli preset clear` | Clear/deactivate the currently active preset. |
| `winsounddeck-cli preset status [--json]` | Show the currently active preset. |
| `winsounddeck-cli daemon start` | Start `winsounddeck-daemon.exe` headlessly if not already running. |
| `winsounddeck-cli daemon stop` | Stop `winsounddeck-daemon.exe` cleanly (never auto-starts). |
| `winsounddeck-cli daemon status [--json]` | Check whether the daemon is running (never auto-starts). |
| `winsounddeck-cli uri register` | Register the per-user `HKCU\Software\Classes\winsounddeck` protocol handler. |
| `winsounddeck-cli uri unregister` | Remove the per-user `winsounddeck://` protocol handler. |
| `winsounddeck-cli uri status [--json]` | Show the current `winsounddeck://` handler registration status. |
| `winsounddeck-cli --uri <winsounddeck://...>` | Execute a `winsounddeck://` preset URI directly. |

**Global Options:**
- `--no-autostart` — Return exit code `3` instead of starting `winsounddeck-daemon.exe` when unreachable.
- `--pipe <pipe_name>` — Override the daemon named pipe path (default: `\\.\pipe\winsounddeck-daemon`).
- `-h, --help` / `-V, --version` — Print usage or version information.

**Exit Codes:** `0` = success, `1` = operational error (preset not found, ambiguous name, daemon/registry error), `2` = invalid arguments or malformed URI, `3` = daemon unreachable.

**Idempotency:** All state-converging commands are safe to call repeatedly:
- Applying an already-active preset reloads its settings and keeps it active (exit `0`).
- `daemon start` exits `0` if already running; `daemon stop` exits `0` if already stopped.
- `uri register` / `uri unregister` succeed cleanly when already in the target state.

### Custom URI Scheme (`winsounddeck://`)

Control decks with an **Open URL** action can trigger presets without knowing where WinSoundDeck is installed:

- `winsounddeck://preset/apply/<id-or-url-encoded-name>` *(optional trailing `/` allowed)*
- `winsounddeck://preset/clear` *(optional trailing `/` allowed)*

**Tips:**
- **Find your preset IDs:** Run `winsounddeck-cli preset list`. Preset IDs are URL-safe lowercase slugs (`[a-z0-9-]+`), so they never need URL-encoding—even when two presets only differ by an emoji (e.g., `Only` and `🔊 Only` get distinct slugs like `only` and `only-2`).
- **Percent-encoded names also work:** Full UTF-8 percent-decoding is supported if you prefer passing display names (spaces or emojis) in the URL.
- **Zero console flash:** When installed, Windows routes `winsounddeck://` links through `winsounddeck-uri.exe`, a lightweight launcher with no terminal window flash. Any URI errors are recorded in `%APPDATA%\winsounddeck\logs\winsounddeck.log`.
- **Installer vs. Portable:** The NSIS installer registers `winsounddeck://` automatically and removes it on uninstall. If you use a portable build or move the folder, run `winsounddeck-cli.exe uri register` once (no admin/UAC required).

---

## 10. Configuration Files & Troubleshooting

WinSoundDeck stores your configuration locally in `%APPDATA%\winsounddeck\`:
- `presets.json` — Saved global presets.
- `app_settings.json` — Pinned apps, device visibility allowlist, and known endpoint history.
- `window_state.json` — Last window size and multi-monitor position.
- `logs\winsounddeck.log` — Diagnostic log for the GUI, daemon, and `winsounddeck-uri.exe`.

If you encounter a Windows audio or device-routing issue, you can run `troubleshoot.ps1` from the repository root to capture a diagnostic snapshot of your Windows WASAPI endpoints and PnP audio devices.
