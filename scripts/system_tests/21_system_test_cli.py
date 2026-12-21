#!/usr/bin/env python3
"""
Interactive end-to-end system test for WinSoundDeck CLI, URI handler,
headless daemon lifecycle, and parallel GUI/tray synchronization.

Assumes no WinSoundDeck processes are running at startup.
Captures the initial active preset and restores it in a finally block
so system state is minimally disturbed when the test finishes.

Usage:
    python scripts/system_tests/21_system_test_cli.py
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time
import urllib.parse
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, Optional

ROOT = Path(__file__).resolve().parent.parent.parent
DEBUG_DIR = ROOT / "target" / "debug"
CLI_EXE = DEBUG_DIR / "winsounddeck-cli.exe"
GUI_EXE = DEBUG_DIR / "WinSoundDeck.exe"
DAEMON_EXE = DEBUG_DIR / "winsounddeck-daemon.exe"
URI_EXE = DEBUG_DIR / "winsounddeck-uri.exe"

TRACKED_PROCESSES = (
    "WinSoundDeck.exe",
    "winsounddeck-daemon.exe",
    "winsounddeck-cli.exe",
    "winsounddeck-uri.exe",
    "audio-ui.exe",
    "audio-daemon.exe",
)


@dataclass
class TestResult:
    test_id: str
    name: str
    kind: str  # "AUTO" or "MANUAL"
    status: str  # "PASS", "FAIL", or "SKIP"
    detail: str = ""


results: list[TestResult] = []


def banner(text: str) -> None:
    line = "=" * 72
    print(f"\n{line}\n{text}\n{line}")


def record(test_id: str, name: str, kind: str, passed: bool, detail: str = "") -> bool:
    status = "PASS" if passed else "FAIL"
    results.append(TestResult(test_id, name, kind, status, detail))
    suffix = f" -- {detail}" if detail else ""
    print(f"  [{status}] {test_id} ({kind}): {name}{suffix}")
    return passed


def record_skip(test_id: str, name: str, kind: str, reason: str) -> None:
    results.append(TestResult(test_id, name, kind, "SKIP", reason))
    print(f"  [SKIP] {test_id} ({kind}): {name} -- {reason}")


def run_cli(*args: str, timeout: float = 15.0) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(CLI_EXE), *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
    )


def cli_json(*args: str) -> tuple[int, Optional[dict], str]:
    proc = run_cli(*args)
    data = None
    if proc.stdout.strip():
        try:
            data = json.loads(proc.stdout)
        except json.JSONDecodeError:
            pass
    err = proc.stderr.strip() or proc.stdout.strip()
    return proc.returncode, data, err


def running_processes() -> list[str]:
    proc = subprocess.run(
        ["tasklist", "/FO", "CSV", "/NH"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    found: set[str] = set()
    lower_tracked = {p.lower(): p for p in TRACKED_PROCESSES}
    for line in proc.stdout.splitlines():
        parts = line.split('","')
        if not parts:
            continue
        exe = parts[0].strip('"').lower()
        if exe in lower_tracked:
            found.add(lower_tracked[exe])
    return sorted(found)


def wait_for_condition(
    predicate: Callable[[], bool],
    timeout_s: float = 4.0,
    interval_s: float = 0.2,
) -> bool:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(interval_s)
    return predicate()


def prompt_ynr(instruction: str) -> str:
    print(f"\n  >>> {instruction}")
    while True:
        choice = input("  Confirm [y=pass / n=fail / r=retry]: ").strip().lower()
        if choice in ("y", "n", "r"):
            return choice
        print("  Please enter 'y', 'n', or 'r'.")


def run_interactive_step(
    test_id: str,
    name: str,
    action: Callable[[], tuple[bool, str]],
    instruction: str,
    retries_retrigger: bool = True,
) -> bool:
    """Run an automated action, then ask the user for y/n/r verification."""
    attempt = 0
    while True:
        attempt += 1
        if attempt == 1 or retries_retrigger:
            auto_ok, auto_detail = action()
            if not auto_ok:
                print(f"  [AUTO CHECK FAILED] {auto_detail}")
                choice = prompt_ynr(
                    f"Action failed ({auto_detail}). Press 'r' to retry, 'n' to record FAIL, or 'y' to override."
                )
                if choice == "r":
                    continue
                return record(test_id, name, "MANUAL", choice == "y", auto_detail)
            print(f"  [auto ok] {auto_detail}")

        choice = prompt_ynr(instruction)
        if choice == "r":
            print("  Retrying step...")
            continue
        return record(
            test_id,
            name,
            "MANUAL",
            choice == "y",
            "confirmed by user" if choice == "y" else "marked failed by user",
        )


def current_active_preset_id() -> Optional[str]:
    code, data, _ = cli_json("preset", "status", "--json")
    if code == 0 and isinstance(data, dict):
        return data.get("active_preset_id")
    return None


def wait_for_active_preset(expected_id: Optional[str], timeout_s: float = 4.0) -> bool:
    return wait_for_condition(
        lambda: current_active_preset_id() == expected_id,
        timeout_s=timeout_s,
    )


def restore_state(initial_active_id: Optional[str], has_initial_snapshot: bool) -> None:
    banner("Cleanup & State Restoration")
    if not has_initial_snapshot:
        print("  Initial preset state was never captured; skipping preset restore.")
        return

    try:
        code, data, _ = cli_json("daemon", "status", "--json")
        is_running = code == 0 and isinstance(data, dict) and bool(data.get("running"))
        if not is_running:
            start_proc = run_cli("daemon", "start")
            if start_proc.returncode != 0:
                print(
                    f"  [WARN] Could not start daemon to restore preset: "
                    f"{start_proc.stderr.strip()}"
                )
                return

        if initial_active_id is None:
            proc = run_cli("preset", "clear")
            if proc.returncode == 0:
                print("  Restored active preset to: none (cleared)")
            else:
                print(f"  [WARN] Failed to clear preset during restore: {proc.stderr.strip()}")
        else:
            proc = run_cli("preset", "apply", initial_active_id)
            if proc.returncode == 0:
                print(f"  Restored active preset to: {initial_active_id}")
            else:
                print(
                    f"  [WARN] Failed to restore preset '{initial_active_id}': "
                    f"{proc.stderr.strip()}"
                )

        stop_proc = run_cli("daemon", "stop")
        if stop_proc.returncode == 0:
            print("  Stopped daemon cleanly.")
        else:
            print(f"  [WARN] daemon stop returned {stop_proc.returncode}: {stop_proc.stderr.strip()}")

        leftover = running_processes()
        if leftover:
            print(f"  [INFO] Remaining processes: {', '.join(leftover)}")
        else:
            print("  No WinSoundDeck processes remaining.")
    except Exception as exc:  # pragma: no cover
        print(f"  [WARN] Exception during cleanup/restore: {exc}")


def print_summary() -> int:
    banner("System Test Summary")
    id_w = max((len(r.test_id) for r in results), default=2)
    kind_w = 6
    status_w = 6
    name_w = max((len(r.name) for r in results), default=4)

    header = f"{'ID':<{id_w}}  {'TYPE':<{kind_w}}  {'STATUS':<{status_w}}  {'TEST':<{name_w}}  DETAIL"
    print(header)
    print("-" * len(header))
    for r in results:
        print(
            f"{r.test_id:<{id_w}}  {r.kind:<{kind_w}}  {r.status:<{status_w}}  "
            f"{r.name:<{name_w}}  {r.detail}"
        )

    passed = sum(1 for r in results if r.status == "PASS")
    failed = sum(1 for r in results if r.status == "FAIL")
    skipped = sum(1 for r in results if r.status == "SKIP")
    print("-" * len(header))
    print(f"Total: {len(results)} | PASS: {passed} | FAIL: {failed} | SKIP: {skipped}")
    return 0 if failed == 0 else 1


def main() -> int:
    banner("WinSoundDeck CLI & URI Interactive System Test")
    print("This script tests:")
    print("  1. Preflight & HKCU URI registration")
    print("  2. Headless CLI daemon lifecycle (without WinSoundDeck.exe)")
    print("  3. CLI preset commands + live GUI & tray sync")
    print("  4. Custom winsounddeck:// URI invocations (zero console flash)")
    print("  5. Daemon stopped under open GUI + offline banner recovery")
    print("  6. Tray Quit cleanup & WinSoundDeck.exe --minimized launch")
    print("\nYour active preset will be captured and restored when the test finishes.")

    initial_active_id: Optional[str] = None
    has_initial_snapshot = False
    gui_proc: Optional[subprocess.Popen] = None

    try:
        # ------------------------------------------------------------------
        # Phase 1: Preflight & Registration
        # ------------------------------------------------------------------
        banner("Stage 1: Preflight & URI Registration")
        missing = [p.name for p in (CLI_EXE, GUI_EXE, DAEMON_EXE, URI_EXE) if not p.exists()]
        if not record(
            "1.1",
            "Debug binaries exist",
            "AUTO",
            not missing,
            "all 4 binaries present" if not missing else f"missing: {', '.join(missing)}",
        ):
            print("\nBuild workspace first: cargo build --workspace --offline")
            return print_summary()

        procs = running_processes()
        record(
            "1.2",
            "No WinSoundDeck processes running at start",
            "AUTO",
            not procs,
            "clean slate" if not procs else f"running: {', '.join(procs)}",
        )

        code, data, err = cli_json("daemon", "status", "--json")
        is_stopped = code == 0 and isinstance(data, dict) and data.get("running") is False
        record(
            "1.3",
            "daemon status --json reports stopped",
            "AUTO",
            is_stopped,
            json.dumps(data) if data else f"exit={code} {err}",
        )

        code, data, err = cli_json("uri", "status", "--json")
        reg_ok = (
            code == 0
            and isinstance(data, dict)
            and bool(data.get("registered"))
            and "winsounddeck-uri.exe" in str(data.get("command", "")).lower()
        )
        record(
            "1.4",
            "HKCU winsounddeck:// handler registered",
            "AUTO",
            reg_ok,
            str(data.get("command")) if isinstance(data, dict) else f"exit={code} {err}",
        )

        # ------------------------------------------------------------------
        # Phase 2: Headless CLI Lifecycle & Baseline Capture
        # ------------------------------------------------------------------
        banner("Stage 2: Headless CLI Daemon Lifecycle")
        stop_idle = run_cli("daemon", "stop")
        record(
            "2.1",
            "daemon stop is idempotent when stopped",
            "AUTO",
            stop_idle.returncode == 0,
            f"exit={stop_idle.returncode} {stop_idle.stdout.strip()}",
        )

        unreach = run_cli("--no-autostart", "preset", "list", "--json")
        record(
            "2.2",
            "preset list --no-autostart exits 3 when stopped",
            "AUTO",
            unreach.returncode == 3,
            f"exit={unreach.returncode}",
        )

        start1 = run_cli("daemon", "start")
        code, dstat, _ = cli_json("daemon", "status", "--json")
        gui_running = "WinSoundDeck.exe" in running_processes()
        record(
            "2.3",
            "daemon start launches headless daemon (no GUI)",
            "AUTO",
            start1.returncode == 0
            and code == 0
            and isinstance(dstat, dict)
            and dstat.get("running") is True
            and not gui_running,
            f"start_exit={start1.returncode}, running={dstat.get('running') if dstat else None}, gui_running={gui_running}",
        )

        start2 = run_cli("daemon", "start")
        record(
            "2.4",
            "daemon start is idempotent when running",
            "AUTO",
            start2.returncode == 0,
            f"exit={start2.returncode} {start2.stdout.strip()}",
        )

        code, plist, err = cli_json("preset", "list", "--json")
        presets = plist.get("presets", []) if isinstance(plist, dict) else []
        if code == 0 and isinstance(plist, dict):
            initial_active_id = plist.get("active_preset_id")
            has_initial_snapshot = True

        record(
            "2.5",
            "Capture baseline active preset & list",
            "AUTO",
            code == 0 and len(presets) >= 2,
            f"initial_active={initial_active_id!r}, count={len(presets)}"
            + (f" ({err})" if code != 0 else ""),
        )

        if len(presets) < 2:
            print("\n  [INFO] Need at least 2 presets to run apply/switch tests.")
            for tid, tname in (
                ("3.1", "Launch WinSoundDeck.exe"),
                ("3.2", "CLI apply Preset A + GUI/tray sync"),
                ("3.3", "CLI apply Preset B by name + GUI/tray/audio sync"),
                ("3.4", "CLI idempotent re-apply Preset B"),
                ("3.5", "CLI clear active preset + GUI/tray sync"),
                ("4.1", "URI apply Preset A (zero console flash)"),
                ("4.2", "URI apply Preset B URL-encoded name + trailing slash"),
                ("4.3", "URI clear active preset"),
            ):
                record_skip(tid, tname, "MANUAL", "fewer than 2 presets configured")
        else:
            preset_a = presets[0]
            preset_b = presets[1]
            # Prefer starting with a preset different from initial_active_id for visibility.
            if initial_active_id == preset_a["id"]:
                preset_a, preset_b = preset_b, preset_a

            print(
                f"\n  Baseline active preset : {initial_active_id!r}\n"
                f"  Test Preset A (by ID)  : id={preset_a['id']!r}, name={preset_a['name']!r}\n"
                f"  Test Preset B (by name): id={preset_b['id']!r}, name={preset_b['name']!r}"
            )

            # --------------------------------------------------------------
            # Phase 3: CLI Preset Control + Live GUI/Tray Sync
            # --------------------------------------------------------------
            banner("Stage 3: CLI Preset Control + Parallel GUI/Tray Sync")

            def launch_gui() -> tuple[bool, str]:
                nonlocal gui_proc
                if "WinSoundDeck.exe" not in running_processes():
                    gui_proc = subprocess.Popen([str(GUI_EXE)])
                ok = wait_for_condition(
                    lambda: "WinSoundDeck.exe" in running_processes(),
                    timeout_s=5.0,
                )
                return ok, "WinSoundDeck.exe process is running"

            run_interactive_step(
                "3.1",
                "Launch WinSoundDeck.exe (online state)",
                launch_gui,
                "Confirm WinSoundDeck window opened, no offline banner is shown, and presets bar is visible.",
                retries_retrigger=False,
            )

            def apply_a_by_id() -> tuple[bool, str]:
                proc = run_cli("preset", "apply", preset_a["id"])
                active = current_active_preset_id()
                ok = proc.returncode == 0 and active == preset_a["id"]
                return ok, f"exit={proc.returncode}, active={active!r} (expected {preset_a['id']!r})"

            run_interactive_step(
                "3.2",
                f"CLI apply Preset A by ID ({preset_a['id']})",
                apply_a_by_id,
                f"Confirm UI highlighted '{preset_a['name']}' and tray checkmark moved to '{preset_a['name']}'.",
            )

            def apply_b_by_name() -> tuple[bool, str]:
                proc = run_cli("preset", "apply", preset_b["name"])
                active = current_active_preset_id()
                ok = proc.returncode == 0 and active == preset_b["id"]
                return ok, f"exit={proc.returncode}, active={active!r} (expected {preset_b['id']!r})"

            run_interactive_step(
                "3.3",
                f"CLI apply Preset B by name ({preset_b['name']})",
                apply_b_by_name,
                f"Confirm UI highlighted '{preset_b['name']}', tray checkmark updated, and audio switched.",
            )

            def reapply_b() -> tuple[bool, str]:
                proc = run_cli("preset", "apply", preset_b["id"])
                active = current_active_preset_id()
                ok = proc.returncode == 0 and active == preset_b["id"]
                return ok, f"exit={proc.returncode}, active={active!r} (stayed {preset_b['id']!r})"

            run_interactive_step(
                "3.4",
                f"CLI idempotent re-apply Preset B ({preset_b['id']})",
                reapply_b,
                f"Confirm '{preset_b['name']}' remained active with no toggle or error.",
            )

            def clear_preset() -> tuple[bool, str]:
                proc = run_cli("preset", "clear")
                active = current_active_preset_id()
                ok = proc.returncode == 0 and active is None
                return ok, f"exit={proc.returncode}, active={active!r} (expected None)"

            run_interactive_step(
                "3.5",
                "CLI clear active preset",
                clear_preset,
                "Confirm NO preset is highlighted in the UI or checked in the tray menu.",
            )

            # --------------------------------------------------------------
            # Phase 4: Custom URI Scheme (Zero Console Flash)
            # --------------------------------------------------------------
            banner("Stage 4: Custom winsounddeck:// URI Invocations")

            def uri_apply_a() -> tuple[bool, str]:
                uri = f"winsounddeck://preset/apply/{preset_a['id']}"
                os.startfile(uri)
                ok = wait_for_active_preset(preset_a["id"], timeout_s=5.0)
                return ok, f"{uri} -> active={current_active_preset_id()!r}"

            run_interactive_step(
                "4.1",
                "URI apply Preset A by slug (no console flash)",
                uri_apply_a,
                f"Confirm NO terminal window flashed, and UI/tray switched to '{preset_a['name']}'.",
            )

            def uri_apply_b_encoded() -> tuple[bool, str]:
                encoded = urllib.parse.quote(preset_b["name"], safe="")
                uri = f"winsounddeck://preset/apply/{encoded}/"
                os.startfile(uri)
                ok = wait_for_active_preset(preset_b["id"], timeout_s=5.0)
                return ok, f"{uri} -> active={current_active_preset_id()!r}"

            run_interactive_step(
                "4.2",
                "URI apply Preset B encoded name + trailing slash",
                uri_apply_b_encoded,
                f"Confirm NO terminal window flashed, and UI/tray switched to '{preset_b['name']}'.",
            )

            def uri_clear() -> tuple[bool, str]:
                uri = "winsounddeck://preset/clear/"
                os.startfile(uri)
                ok = wait_for_active_preset(None, timeout_s=5.0)
                return ok, f"{uri} -> active={current_active_preset_id()!r}"

            run_interactive_step(
                "4.3",
                "URI clear active preset",
                uri_clear,
                "Confirm NO terminal window flashed, and UI/tray cleared the active preset.",
            )

        # ------------------------------------------------------------------
        # Phase 5: Daemon Stop Under Open GUI & Recovery
        # ------------------------------------------------------------------
        banner("Stage 5: Daemon Offline Banner & GUI Recovery")

        def stop_under_gui() -> tuple[bool, str]:
            stop1 = run_cli("daemon", "stop")
            stop2 = run_cli("daemon", "stop")
            code, dstat, _ = cli_json("daemon", "status", "--json")
            ok = (
                stop1.returncode == 0
                and stop2.returncode == 0
                and code == 0
                and isinstance(dstat, dict)
                and dstat.get("running") is False
            )
            return ok, f"stop1={stop1.returncode}, stop2={stop2.returncode}, running={dstat.get('running') if dstat else None}"

        run_interactive_step(
            "5.1",
            "CLI daemon stop while GUI is open",
            stop_under_gui,
            "Confirm WinSoundDeck shows the red offline warning banner with 'Start Daemon' and the tray cleared stale presets.",
        )

        def check_daemon_restarted() -> tuple[bool, str]:
            print("\n  Action required: Click the 'Start Daemon' button in WinSoundDeck.")
            input("  Press Enter once you have clicked 'Start Daemon'... ")
            ok = wait_for_condition(
                lambda: cli_json("daemon", "status", "--json")[1] == {
                    "running": True,
                    "pipe": r"\\.\pipe\winsounddeck-daemon",
                },
                timeout_s=6.0,
            )
            _, dstat, _ = cli_json("daemon", "status", "--json")
            return ok, f"daemon status={dstat}"

        run_interactive_step(
            "5.2",
            "GUI Start Daemon button recovers daemon",
            check_daemon_restarted,
            "Confirm the offline banner disappeared and presets repopulated in both the UI and tray menu.",
        )

        # ------------------------------------------------------------------
        # Phase 6: Tray Quit Cleanup & --minimized Launch
        # ------------------------------------------------------------------
        banner("Stage 6: Tray Quit Cleanup & --minimized Startup")

        def check_tray_quit() -> tuple[bool, str]:
            print("\n  Action required: Right-click the WinSoundDeck tray icon and click 'Quit'.")
            input("  Press Enter once you have clicked 'Quit'... ")
            ok = wait_for_condition(lambda: not running_processes(), timeout_s=6.0)
            left = running_processes()
            return ok, "all processes exited" if ok else f"still running: {', '.join(left)}"

        run_interactive_step(
            "6.1",
            "Tray Quit stops both GUI and daemon",
            check_tray_quit,
            "Confirm both the window and tray icon disappeared cleanly.",
            retries_retrigger=True,
        )

        def launch_minimized() -> tuple[bool, str]:
            subprocess.Popen([str(GUI_EXE), "--minimized"])
            ok = wait_for_condition(
                lambda: "WinSoundDeck.exe" in running_processes()
                and "winsounddeck-daemon.exe" in running_processes(),
                timeout_s=6.0,
            )
            return ok, f"running={running_processes()}"

        run_interactive_step(
            "6.2",
            "WinSoundDeck.exe --minimized starts in tray only",
            launch_minimized,
            "Confirm NO main window appeared on screen and the WinSoundDeck tray icon is present.",
        )

        def final_tray_quit() -> tuple[bool, str]:
            print("\n  Action required: Right-click the WinSoundDeck tray icon and click 'Quit'.")
            input("  Press Enter once you have clicked 'Quit'... ")
            ok = wait_for_condition(lambda: not running_processes(), timeout_s=6.0)
            left = running_processes()
            return ok, "all processes exited" if ok else f"still running: {', '.join(left)}"

        run_interactive_step(
            "6.3",
            "Final tray Quit before preset restore",
            final_tray_quit,
            "Confirm WinSoundDeck exited cleanly.",
        )

    except KeyboardInterrupt:
        print("\n\n  [ABORTED] Test interrupted by user (Ctrl+C).")
    finally:
        restore_state(initial_active_id, has_initial_snapshot)

    return print_summary()


if __name__ == "__main__":
    sys.exit(main())
