---
afx: true
type: JOURNAL
owner: "@richard-sentino"
created_at: "2026-12-05T01:21:55.000Z"
updated_at: "2026-12-05T01:46:20.000Z"
tags: ["03-vault-lifecycle", "journal"]
---

# Journal - Vault Lifecycle

<!-- prefix: VL -->

## Captures

---

## Discussions

### VL-D001 - Scope and split

`status:active` `2026-12-05T01:21:55.000Z` `[kickoff, scope]`

**Context**: After Sprint 02 the owner asked what could be added the same day, then approved six items plus more visual polish with good colour contrast.

**Summary**: Create a vault, upgrade KDBX 3.x, change the master key, atomic batches, editor fixes, list markers, and a visual identity pass. Lead wrote the spec and command stubs; core and app phases run in parallel as sub-agents, interop follows the core.

**Decisions**:

- Sub-agent briefs point at this sprint brief instead of repeating it, to keep token use down.
- Commits are single-line titles grouped by related files (see `AGENTS.md`).

**Related Files**: docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md
**Participants**: @richard-sentino

---

### VL-D002 - Results, the KDBX 4.0 gap, and colours

`status:active` `2026-12-05T01:46:20.000Z` `[results, kdbx40, contrast]`

**Context**: Core and app phases ran in parallel as Sonnet sub-agents; the Haiku interop phase followed the core.

**Summary**: All six items are implemented. The interop phase found that a vault KeePassXC had last saved opened read-only: KeePassXC writes KDBX 4.0 unless a 4.1-only feature is used, and the `keepass` crate can only write 4.1. Since that covers most real vaults, 4.0 vaults now open writable and are saved as 4.1 once the preservation guard passes. Full gate: 151 tests, round trip 137/137.

**Decisions**:

- KDBX 4.0 is saved as 4.1 without an explicit step (KeePassXC would otherwise rewrite it as 4.0 and force an upgrade on every round trip).
- KDBX 3.x upgrade is explicit, keeps the vault's key-derivation settings, and accepts only two structural differences (see the sprint's open question 1).
- New vaults: AES-256, Argon2d, 64 MiB, 10 iterations, recycle bin enabled.
- A new entry's Done uses two batches (create, then TOTP and attachments) because a batch can't reference an id it has just created.

**Tips/Ideas**:

- Accent colours. Light: primary #A9441A, tint #F8E4D8, link #9A3D16, ring #C0562A. Dark: primary #E58A5C, tint #3B2A20, link #F0A07A, ring #E58A5C.
- Contrast (light / dark): page text 16.44 / 15.92; quiet text 6.74 / 8.02; primary button 5.95 / 7.28; link 6.55 / 8.75; danger 6.22 / 6.63; selected-row text 11.52 / 11.41; selected-row quiet text 5.76 / 5.97; warning strip 13.92 / 12.96; accent icon 5.66 / 7.10; focus ring 4.34 / 7.10; input outline 3.63 / 4.00. A unit test checks 44 pairs per mode (text at least 4.5, icons and outlines at least 3.0).
- Left open: passkey attributes still show as custom fields in the editor; duplicating while the editor is open switches selection without asking; the refuse-upgrade path is covered by guard unit tests only.

**Related Files**: crates/oxidevault-core/src/vault.rs, crates/oxidevault-core/src/guard.rs, crates/oxidevault-app/src/theme.rs, scripts/interop-roundtrip.sh
**Participants**: @richard-sentino

---

## Prompt Captures
