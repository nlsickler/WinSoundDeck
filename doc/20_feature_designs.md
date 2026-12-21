# Feature Designs

This index routes to individual feature design documents for **WinSoundDeck**. Each document captures the motivation, proposed architecture, trade-offs, and open review questions for a specific feature prior to implementation.

## Active & Proposed Designs

| Feature | Summary |
| :--- | :--- |
| [CLI & URI Preset Control](21_cli_design.md) | Separate CLI executable (`winsounddeck-cli.exe`) + `winsounddeck://` custom URI scheme over the existing Named Pipe for control decks (Stream Deck, PhoneBox, AHK, scripts). |

## Related Documentation

- [00_high_level_spec.md](00_high_level_spec.md) — Product scope and high-level requirements
- [02_development_guidelines.md](02_development_guidelines.md) — Crate boundaries, COM safety, and coding standards
- [04_design_decisions.md](04_design_decisions.md) — Accepted architectural decisions (ADRs)
- [10_architecture.md](10_architecture.md) — Current crate map and runtime workflows
