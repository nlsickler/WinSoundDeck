---
name: delegate-implementation
description: >-
  Orchestrates large, multi-phase feature implementations using Gemini Helium (High) sub-agents.
  The user acts as architect/product owner; the main agent acts as orchestrator, code reviewer,
  and git manager. Only use for large implementation tasks with explicit user permission.
---

# Delegate Implementation Workflow

> **Usage Gate:** Use this skill **only** for large implementation tasks (e.g., approved multi-phase features) and **only** with explicit user permission.

## Roles

- **User (Architect / Product Owner):** Approves scope, phases, architectural/product decisions, and final system testing.
- **Main Agent (Orchestrator, Reviewer, & Git Manager):** Scopes each phase brief, spawns **Gemini Helium (High)** sub-agents, reviews every diff carefully, sends targeted review feedback back to the same sub-agent session when possible, runs/verifies quality gates, and creates one clean git commit checkpoint per phase.
- **Sub-Agent (`Gemini Helium (High)`):** Implements one phase at a time following `AGENTS.md` (TDD Red → Green → Refactor) and `doc/02_development_guidelines.md`, runs builds and tests, and returns a concise summary—**never** committing to git.

## Orchestration Rules

1. **Confirm Architectural Changes with the User First:**
   - Before deviating from the approved design (e.g., adding an extra binary, changing CLI grammar, altering lifecycle/IPC contracts), **ask the user**—*unless* the fallback was already explicitly documented as an approved backup option in the design doc.
2. **Spawn Sub-Agents on `Gemini Helium (High)`:**
   - Invoke with `Model: "Gemini Helium (High)"`, `TypeName: "self"`, and a phase-specific `Role` (e.g., `Phase 1 Engineer`).
   - Include in every brief:
     - Exact phase scope from the design doc's **`Approved`** section.
     - **Build & test permission:** Explicitly allow `cargo build`, `cargo test`, `.\scripts\lint.ps1`, and `node --test`.
     - **Safety rules:** Do **not** run commands that modify the user's live audio setup, stop running `WinSoundDeck` / `winsounddeck-daemon` processes, or send mutating requests to the live default named pipe (`\\.\pipe\winsounddeck-daemon`). Use isolated mock/test pipes and temp keys/dirs.
     - **No git commits:** State explicitly that the sub-agent must **not** run `git commit` or `git push`.
     - **Offline hygiene:** Use `--offline` and do not introduce external crates not already in `Cargo.lock` without approval.
     - **Idempotency & Refactoring:** Follow `doc/02_development_guidelines.md` (idempotency by default, narrow `unsafe` with `// SAFETY:` comments, prune dead surface area, eliminate duplication).
3. **Review Diffs & Reuse Sessions for Fixes:**
   - When a sub-agent completes, inspect the modified files and `git status -s` directly rather than trusting the summary blindly.
   - If review reveals bugs, missing edge cases, or polish items, **reuse the existing sub-agent session via `send_message`** (using its `conversationId`) to preserve its context and avoid spending tokens re-explaining the task.
4. **Verify & Commit One Checkpoint per Phase:**
   - Confirm the required verification gates pass after the final edit:
     - `.\scripts\lint.ps1`
     - `cargo build --workspace --offline`
     - `cargo test --workspace --offline`
     - `cargo test -p audio-ui --features portable --offline`
     - `node --test crates/audio-ui/tests/*.test.mjs` (when frontend JS changes)
   - Update checked-off phase items in the feature design doc.
   - Create a clean conventional commit checkpoint (e.g., `feat(phase-1): ...`) before starting the next phase so each phase serves as a clean undo point.
5. **Hand Off for System Testing:**
   - After the final approved phase is committed, summarize all phase commits and notify the user that the feature is ready for system testing (optionally using `create-system-test`).
