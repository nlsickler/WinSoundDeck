---
name: design-feature
description: >-
  Drafts and iterates on sequential feature design documents under doc/ (e.g., doc/22_<slug>_design.md),
  updates the doc/20_feature_designs.md router table, gathers architect/product-owner feedback, and
  structures the Implementation section into Approved phases and a MoSCoW-prioritized Backlog.
---

# Design Feature Workflow

Use this skill when designing a new feature for **WinSoundDeck** before writing implementation code.

## 1. Determine the Next Design Document Number

1. List existing `doc/2*_*.md` files and read [doc/20_feature_designs.md](../../../doc/20_feature_designs.md).
2. Pick the next sequential integer after the highest existing `2N_*.md` file (e.g., if `21_cli_design.md` is the highest, create `doc/22_<short_slug>_design.md`).

## 2. Draft & Refine Interactively with the User

1. Inspect the relevant workspace crates, IPC protocol, and existing docs (`doc/10_architecture.md`, `doc/02_development_guidelines.md`, `doc/04_design_decisions.md`) so the design is grounded in real symbols and constraints.
2. Present architectural options, trade-offs, and a clear recommendation when multiple viable approaches exist.
3. Ask targeted clarifying questions (use concise bullet points so the user can answer in a single turn).
4. Record resolved choices under **Resolved Design Decisions** and update the document in place as the user comments in their editor.
5. Check **Idempotency by Default** (from `doc/02_development_guidelines.md`) for any state-converging IPC, CLI, URI, or OS integration commands.

## 3. Required Document Structure (`doc/NN_<slug>_design.md`)

- **Header:** `**Status:**` (maintained *inside* this document, not in the router), `**Date:**`, and `**Related:**` links.
- **Motivation & Scope:** Explicitly separate **In Scope** from deferred/backlog capabilities.
- **Architecture Overview:** Concise Mermaid diagram + crate/boundary impacts.
- **Detailed Design Sections:** Protocol/CLI/UI/lifecycle details, edge cases, and error handling.
- **Resolved Design Decisions:** Numbered record of user-approved decisions.
- **Implementation:** Always include two subsections:
  - **`### Approved`:** Organized into commit-checkpoint phases (`#### Phase 1 — ...`, `#### Phase 2 — ...`, etc.). **Never add items to `Approved` without explicit user sign-off** (unless the user explicitly asks you to seed it for their audit).
  - **`### Backlog`:** Prioritized using the GitHub/MoSCoW labels from [doc/03_backlog.md](../../../doc/03_backlog.md) (`Must Have`, `Should Have`, `Could Have`, `Won't Have`). You may freely add or refine items in `Backlog`.

## 4. Update the Router Table (`doc/20_feature_designs.md`)

- Add a row to the table in [doc/20_feature_designs.md](../../../doc/20_feature_designs.md) using the exact two-column format:
  `| [Feature Name](NN_<slug>_design.md) | One-sentence summary. |`
- Do **not** add raw filename (`Document`) or `Status` columns—status lives exclusively inside the individual design document so the router never drifts out of sync.

## 5. Checkpoint Commit

- Once the user signs off on the design (or explicitly asks to commit), commit the design doc and router update with a conventional `docs:` commit (e.g., `docs: add <feature> design spec`).
- Record significant, lasting architectural choices in [doc/04_design_decisions.md](../../../doc/04_design_decisions.md) as well.
