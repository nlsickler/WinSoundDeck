---
name: create-system-test
description: >-
  Creates an interactive Python end-to-end system test script under scripts/system_tests/
  tailored to a feature design doc, following the exact patterns of
  scripts/system_tests/21_system_test_cli.py (AUTO + MANUAL y/n/r steps, state capture &
  restore, and final summary table).
---

# Create System Test Workflow

Use this skill to generate an interactive, end-to-end Python 3 system test script for a feature design document under `doc/`.

## 1. Inputs & Output Naming

- **Input:** A feature design doc `doc/NN_<slug>_design.md` (does not require a clean context—use any relevant decisions/results already in the conversation).
- **Output:** `scripts/system_tests/NN_system_test_<slug>.py` matching the design document's numeric prefix `NN` (modeled after [scripts/system_tests/21_system_test_cli.py](../../../scripts/system_tests/21_system_test_cli.py)).

## 2. Required Patterns (Mirror `21_system_test_cli.py`)

Follow every interaction and structural convention from [scripts/system_tests/21_system_test_cli.py](../../../scripts/system_tests/21_system_test_cli.py):

1. **Standard library only:** No third-party pip packages (`subprocess`, `json`, `os`, `sys`, `time`, `dataclasses`, `pathlib`, etc.).
2. **Resolve repo root correctly:** `ROOT = Path(__file__).resolve().parent.parent.parent`.
3. **Structured results & reporting:**
   - Use a `TestResult(test_id, name, kind, status, detail)` dataclass (`kind` in `"AUTO"` / `"MANUAL"`, `status` in `"PASS"` / `"FAIL"` / `"SKIP"`).
   - Print stage banners (`banner(...)`) and record/print each result immediately as it completes (`[PASS]`, `[FAIL]`, `[SKIP]`).
   - Print an aligned summary table at the end (`ID`, `TYPE`, `STATUS`, `TEST`, `DETAIL`) plus `Total | PASS | FAIL | SKIP` counts, exiting `0` only if `failed == 0`.
4. **Automate as much as possible; prompt `y/n/r` for visual/manual checks:**
   - Use `prompt_ynr(instruction)` accepting strictly `y` (pass), `n` (fail), or `r` (retry).
   - Wrap manual/parallel-observation checks in `run_interactive_step(...)` so pressing `r` re-runs the automated action (e.g., re-applies a preset or re-triggers a URI) if the user missed watching the UI/tray/audio.
   - Tailor test stages directly to the feature under test (preflight/clean-slate checks, core automated flows, parallel GUI/tray sync checks, error/edge/recovery paths, and shutdown/cleanup).
5. **State capture & restoration (`try ... finally`):**
   - **Always prefer** capturing the user's initial system state at startup (e.g., baseline active preset, running state, relevant config) and restoring it inside a `finally:` block—including on test failure or `Ctrl+C`—unless restoring that state is genuinely impossible (in which case document why at the top of the script and warn the user).
   - Stop any temporary processes started by the script so the system is returned cleanly.
6. **Zero-assumption preflight:**
   - Verify required binaries exist in `target/debug/` before running tests, and check whether conflicting/running WinSoundDeck processes exist at startup.

## 3. Verification & Hygiene

1. Run `python -m py_compile scripts/system_tests/NN_system_test_<slug>.py` to verify syntax.
2. Delete the generated `scripts/system_tests/__pycache__/` directory afterward so the working tree stays clean.
3. Do **not** execute the live system test script automatically unless the user asks—hand them the exact `python .\scripts\system_tests\NN_system_test_<slug>.py` command to run interactively.
