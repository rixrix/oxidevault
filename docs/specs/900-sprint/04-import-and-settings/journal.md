---
afx: true
type: JOURNAL
owner: "@richard-sentino"
created_at: "2026-12-05T01:57:36.000Z"
updated_at: "2026-12-05T04:31:00.000Z"
tags: ["04-import-and-settings", "journal"]
---

# Journal - Import and Settings

<!-- prefix: IS -->

## Captures

---

## Discussions

### IS-D001 - Scope and split

`status:active` `2026-12-05T01:57:36.000Z` `[kickoff, scope]`

**Context**: Importing 1Password and Bitwarden exports, then a 13-item batch including importers (LastPass added), vault settings and the Sprint 03 loose ends.

**Summary**: Importers are pure parsers producing a plan that the UI previews and the vault applies atomically. The spec and stubs come first, then implementation, then samples and interop.

**Decisions**:

- New dependencies approved: a JSON parser and a zip reader; `csv` added for the CSV formats.
- Real exports contain real secrets: testing uses throwaway accounts, and real export files never go into the repo.

**Related Files**: docs/specs/900-sprint/04-import-and-settings/04-import-and-settings.md
**Participants**: @richard-sentino

---

### IS-D002 - Security hardening

`status:active` `2026-12-05T05:12:58.000Z` `[security, phase-5]`

**Context**: Phase 5 took the items from a security-review brief that need no new tooling.

**Summary**: Tamper tests, backup before save, a wider compatibility corpus, visible warnings, a threat model and a checklist for cryptographic code paths. The tamper tests showed that a file could declare an unbounded key-derivation cost and hang unlock; unlock now reads the header framing first and refuses absurd costs.

**Decisions**:

- The backup is one encrypted copy named `<name>.old.kdbx`, on by default; a failed backup stops the save.
- The cost check uses generous ceilings (1,000,000,000 AES rounds; 4 GiB and 256 GiB of total Argon2 passes; parallelism 255) so no ordinary vault is refused. It parses framing only and leaves anything unreadable to the vault library.
- Trailing bytes after a KDBX 4 file are left as the vault library handles them and recorded as a finding.

**Related Files**: crates/oxidevault-core/src/kdf_limit.rs, crates/oxidevault-core/src/save.rs, crates/oxidevault-core/tests/{tamper,backup,corpus}.rs, docs/security/threat-model.md, docs/security/crypto-checklist.md
**Participants**: @richard-sentino
