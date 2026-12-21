# WinSoundDeck

**Lightweight, driver-free audio routing, per-app multi-output mixing, and one-click hardware presets for Windows 10 & 11.**

WinSoundDeck gives you full control over where every application plays, how loud it is on each output device, and how your Windows audio defaults behave—without installing virtual audio cables, kernel drivers, or bloated peripheral suites.

<table>
  <tr>
    <td align="center"><img src="doc/images/apps-tab.png" alt="WinSoundDeck Apps Tab" width="340" /><br/><sub><b>Apps View</b> — Per-app routing, pinning &amp; filters</sub></td>
    <td align="center"><img src="doc/images/devices-tab.png" alt="WinSoundDeck Devices Tab" width="340" /><br/><sub><b>Devices View</b> — Vertical fader deck per output</sub></td>
  </tr>
</table>

---

## Why WinSoundDeck?

WinSoundDeck was inspired by a combination of **EarTrumpet**, **SteelSeries Sonar**, and **Logitech MIXLINE**. Ater using and trying to use each of this applications in my local setup, I found that none really met my requirements and needs.  While there are parts of these applications that WinSoundDeck does not attempt to solve (that I'll miss), the streamlined UI, flexible presets, tiny footprint, and routing flexibility (without virtual audio cables) are features that I appreaciate - and hope others will too.

### Detials

- **Zero Virtual Drivers:** Works directly with Windows Core Audio in user mode. No virtual sound cards cluttering your Windows Sound settings, no forced surround downmixing, and no audio drop-outs from driver crashes.
- **Two Views for Any Workflow:** Manage routing **per-application** in the **Apps** tab, or switch to the **Devices** tab for a compact vertical-fader sound deck organized by output device.
- **Play to Multiple Devices at Once:** Send an app to your headphones *and* mirror it to desktop speakers or a TV simultaneously—each with its own independent volume slider. *(Note: primary routing is persisted by Windows, while multi-output mirroring requires WinSoundDeck to stay running in the system tray.)*
- **Dock & Headset Resilient:** Automatically recovers your routes and active preset when you plug or unplug a USB-C dock, monitor, or Bluetooth headset.
- **Tiny Footprint:** Built in native Rust + Tauri with zero telemetry, no account required, and an optional **Launch at Windows login** toggle.

---

## Key Features

### 🎛️ Apps & Devices Mixer Views
- **Apps Tab:** View **Playing**, **Idle**, and **Offline** apps with native Windows app icons, live in-track peak meters, multi-PID grouping, and one-click **Pin (`📌`)** to keep an app's routes and volumes saved across restarts.
- **Devices Tab:** High-density vertical fader strips with app icons on top, click-to-toggle routing, quick **Default** / **Comms** / **Mute** controls per device, and a right-click menu to **Pin** or **Set as Primary Output**.
- **Contextual Filters:** A compact bottom-right filter menu lets you toggle **Idle Apps**, **Offline Apps**, **Disconnected Devices**, or **Clear Unpinned** without cluttering the main window.

### ⚡ One-Click Global Presets
- Save your entire audio setup—hardware volumes, mute states, Windows **Default** and **Communications** roles, and per-app routes/mirrors—as named presets.
- Switch presets from the main window or directly from the **System Tray** icon.
- Clearing an active preset cleanly restores your pre-preset hardware volumes and Windows defaults.

### 🔌 Clean Device Management (`Sys` & `I/O Vis.`)
- **System (`Sys`) Tab:** Adjust device volume/mute, live peak meters, and Windows **Default** / **Comms** roles for outputs and microphones. Right-click any device to **Hide** it.
- **I/O Visibility (`I/O Vis.`):** Hide unused HDMI monitors or virtual outputs from your mixer, view offline device history, jump to Windows Bluetooth settings, or clean up stale offline entries.

### 🤖 CLI & Control Deck Automation (`winsounddeck-cli` & `winsounddeck://`)
- **Built for Stream Decks & Scripts:** Trigger presets, query status (`--json`), or start/stop the headless audio daemon from **Elgato Stream Deck**, **PhoneBox**, **Bitfocus Companion**, **AutoHotkey**, or PowerShell—no GUI window required.
- **Zero-Flash Custom URIs:** Open `winsounddeck://preset/apply/<slug>` or `winsounddeck://preset/clear` from any URL action with full UTF-8/emoji decoding and **no terminal flash** (routed via `winsounddeck-uri.exe`).
- **Idempotent & Emoji-Safe:** Presets accept exact URL-safe ID slugs or case-insensitive display names, and re-applying an active preset reloads it cleanly. See the [CLI & Automation section in the User Manual](doc/99_User_Manual.md#9-cli--automation).

---

## Getting Started

### Download & Run (Windows 10 / 11, x64)
Grab the latest build from **GitHub Releases**:

- **Portable (`WinSoundDeck-portable.exe`):** Single self-contained executable—run it from anywhere with no installation required.
- **Installer (`WinSoundDeck_*_x64-setup.exe`):** Standard Windows installer with Start Menu shortcut, automatic `winsounddeck://` handler registration, and clean upgrade/uninstall hooks (bundles `winsounddeck-cli.exe` and `winsounddeck-uri.exe`).
- **Standalone CLI (`winsounddeck-cli.exe`):** Lightweight command-line client for automation and control decks.

Once running, WinSoundDeck lives in your **System Tray** and remembers its window position across multi-monitor setups.

---

## How It Compares

Looking at how WinSoundDeck stacks up against **EarTrumpet**, **SteelSeries GG Sonar**, or **Logitech MIXLINE**? See [doc/01_available_alternatives.md](doc/01_available_alternatives.md).

---

## Documentation & Contributing

- [User Manual](doc/99_User_Manual.md)
- [Development Guidelines & Building from Source](doc/02_development_guidelines.md)
- [High-Level Architecture & Spec](doc/00_high_level_spec.md)
- [Design Decisions](doc/04_design_decisions.md)
- [Creating a Release](doc/05_create_release.md)

---

## AI Disclaimer

This entire application was written primarily by AI (Gemini 4 Hydrogen).  While I don't know Rust, I defined the architecture, requirements and performed all testing and some extensive dogfooding as part my daily home and work workflows.

I've found it useful, maybe you will too.

---

## License

Dual-licensed under either of:

- **MIT License** ([LICENSE](LICENSE))
- **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE))

at your option.
