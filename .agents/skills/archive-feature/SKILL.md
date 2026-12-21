---
name: archive-feature
description: >-
  Audits a completed feature design document (doc/NN_<slug>_design.md) against the actual
  implementation, promotes any missing key details into the main spec body, removes the
  Implementation section, marks the document as Implemented (Archived) in place, and converts
  its Backlog items into GitHub Issues (enhancement + MoSCoW label + Issue Type Feature)
  after previewing them for user confirmation.
---

# Archive Feature Workflow

Use this skill once a feature design document under `doc/NN_<slug>_design.md` has been implemented, system-tested, and shipped.

## 1. Audit Against Implementation

1. Read `doc/NN_<slug>_design.md` alongside the actual implemented code, CLI/IPC surface, tests, and `doc/04_design_decisions.md`.
2. Identify any drift between the design doc and what actually shipped:
   - Outdated command names, binary names, flags, exit codes, diagrams, or file paths.
   - Key behaviors or architectural decisions that were only recorded inside `## Implementation` (e.g., `idempotency`, fallback paths, installer hooks, launcher shims, log deduplication).
3. Update the main body of `doc/NN_<slug>_design.md` so it serves as an accurate, self-contained historical & reference spec.
4. Set the header status to `**Status:** Implemented (Archived)` and keep the file **in place** (do not move it to a subfolder, so links from `doc/20_feature_designs.md` and system test scripts remain valid).
5. Leave `doc/20_feature_designs.md` and `scripts/system_tests/NN_system_test_<slug>.py` untouched.

## 2. Extract Backlog Items & Preview GitHub Issues

1. Collect every unchecked item under `### Backlog` in `## Implementation`.
2. Check existing repository labels and issues to avoid duplicates:
   - `gh label list`
   - `gh issue list --state all --limit 50`
3. Draft each proposed GitHub issue with:
   - **Title:** Clear, concise imperative title.
   - **Issue Type:** `Feature` (using GitHub native Issue Type; note if the API/CLI requires a GraphQL call or fallback when `gh issue create --type` isn't supported).
   - **Labels:** `enhancement` + the matching MoSCoW label (`Must Have`, `Should Have`, `Could Have`, or `Won't Have`) from `doc/03_backlog.md`.
   - **Body:** Fleshed-out description including:
     - **Context** (linking back to `doc/NN_<slug>_design.md` and relevant commits/files)
     - **Proposed Scope / Behavior**
     - **Acceptance Criteria**
     - **Notes / Trade-offs** (e.g., Idempotency by Default expectations where applicable)
4. **Always preview** the drafted titles, Issue Type, labels, and summaries/bodies to the user and wait for explicit confirmation before calling `gh issue create`.

## 3. Create Confirmed GitHub Issues & Remove `## Implementation`

1. After user confirmation, create the approved issues on GitHub (checking/applying Issue Type `Feature`, label `enhancement`, and MoSCoW label).
   - *(Optional grouping: if items are closely related phases of a larger initiative, link them as **sub-issues** of a tracking parent issue; for cross-feature roadmap tracking, add them to a **GitHub Project**.)*
2. Remove the `## Implementation` section from `doc/NN_<slug>_design.md`.
   - Optionally note a concise `See [GitHub Issues](https://github.com/nlsickler/WinSoundDeck/issues) for deferred enhancements.` line referencing the newly created issue numbers (`#X`, `#Y`, ...), without leaving a duplicate checklist behind.
3. Verify no stale links or references were introduced, and commit the documentation update cleanly (e.g., `docs: archive <feature> design doc`).
