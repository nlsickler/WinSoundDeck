---
name: update-docs
description: >-
  Pre-release documentation and diagnostics audit: reviews README.md for marketable new features,
  updates doc/99_User_Manual.md with new user-facing interactions and examples, and checks whether
  troubleshoot.ps1 needs new diagnostic snapshots. Skip when a release only contains internal
  refactors or minor bug fixes with no user-facing workflow changes.
---

# Update Documentation Workflow

Use this skill **before cutting a release** when a milestone introduces new user-facing features or workflows.

> **When to skip:** Bug fixes, internal refactors, or small polish changes that do not alter user interactions or marketable capabilities do not require running this workflow.

## 1. Review What Changed Since the Last Release

1. Inspect recent commits/tags (e.g., `git log <last-tag>..HEAD --oneline`) and any newly implemented or archived feature design docs under `doc/`.
2. Identify user-facing additions:
   - New UI tabs, controls, flags, CLI subcommands, URI schemes, or packaging artifacts
   - Changed executable names, config files, logs, or registry keys
   - Features worth highlighting in `README.md`

## 2. Audit `README.md`

- Add or update **Key Features** entries for genuinely marketable new capabilities—keep descriptions concise, benefit-focused, and accurate to what shipped.
- Update **Getting Started** if release artifacts, installer behavior, or standalone binaries changed.
- Leave unrelated user-written prose untouched to keep diffs focused.

## 3. Audit `doc/99_User_Manual.md`

- Update existing sections whose interactions changed (e.g., tray behavior, startup flags, offline banners, binary names).
- Add dedicated sections with clear command tables, tips, and examples for major new workflows (e.g., CLI/Automation).
- Keep configuration file paths, log paths, and troubleshooting references accurate.

## 4. Audit `troubleshoot.ps1`

Check whether new diagnostics belong in [troubleshoot.ps1](../../../troubleshoot.ps1) (keeping it **strictly read-only**—never mutate live audio state or registry keys):
- Updated executable/process names (e.g., `WinSoundDeck`, `winsounddeck-daemon`, `winsounddeck-cli`, `winsounddeck-uri`)
- Event Log filter regexes
- New configuration files, logs, daemon pipe/status checks, or registry entries (e.g., `HKCU\Software\Classes\winsounddeck`)

Verify syntax after editing `troubleshoot.ps1` via PowerShell parser check (`[System.Management.Automation.Language.Parser]::ParseFile(...)`).

## 5. Commit

- Review `git diff` to ensure docs match the shipped code, and commit with a clean `docs:` message (e.g., `docs: update README, user manual, and troubleshoot.ps1 for vX.Y.Z`).
