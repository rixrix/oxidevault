---
afx: true
type: RES
status: Draft
owner: "@richard-sentino"
created_at: "2026-12-04T12:55:00.000Z"
updated_at: "2027-01-02T01:30:05.372Z"
tags: ["research", "kdbx", "vault-first-slice"]
---

# KDBX library review

## Decision in 1.0.0

The [workspace](../../Cargo.toml) pins `keepass` 0.18.5 with `save_kdbx4`. The [upstream library](https://github.com/sseemayer/keepass-rs) describes KDBX 4 writing as experimental. OxideVault checks preservation in the [guard](../../crates/oxidevault-core/src/guard.rs) and uses the [save path](../../crates/oxidevault-core/src/save.rs) for replacement. The [format specification](https://keepass.info/help/kb/kdbx.html) describes the container. The following limits apply to OxideVault.

| Input | Behaviour |
| --- | --- |
| KDBX 3.x | Opens read-only. The user can explicitly upgrade to KDBX 4. |
| KDBX 4.0 | Opens for reading. Saving writes 4.1 with notice. |
| KDBX 4.1 | Supports reading and writing when the app can preserve the contents. |

When preservation fails, keep the original intact. The [round-trip suite](../../crates/oxidevault-core/tests/support/interop-roundtrip.sh) exercises both editors, failed writes and upgrades on synthetic vaults. See [compatibility and recovery](../../README.md#vault-compatibility) before testing another producer.

## Original selection criteria

Sprint 1 (`vault-first-slice`) needed a Rust library that reads and writes KDBX 4.x without home-made crypto, under a licence compatible with an open-source app, and without silently dropping data KeePassXC wrote.

---

## Findings

### Candidates (crates.io, 2026-12-04)

| Crate                       | Licence | Read                        | Write                                                                  | Notes                                                                                                                                                                                                                                              |
| --------------------------- | ------- | --------------------------- | ---------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `keepass` 0.18.5            | MIT     | KDB, KDBX 3.1, KDBX 4.0/4.1 | KDBX 4 only (`save_kdbx4`; README calls KDBX 4.1 writing experimental) | Most established Rust KDBX library. Model has history, custom data, attachments, tags, KDBX 4.1 fields. Exposes `Database::get_xml` for the decrypted inner XML, which the guard needs. Uses RustCrypto, `secrecy`/`zeroize` for protected values. |
| `keepass-ng` 0.12.0         | —       | —                           | —                                                                      | Fork "with enhancements"; smaller user base. Not reviewed in depth.                                                                                                                                                                                |
| `foldpass-keepass-rs` 0.5.0 | —       | —                           | —                                                                      | Single-product fork of `keepass`. Not reviewed in depth.                                                                                                                                                                                           |
| `kdbx-rs` 0.5.2             | —       | KDBX                        | KDBX                                                                   | Older, less active. Not reviewed in depth.                                                                                                                                                                                                         |
| `keepassxcr` 0.3.1          | —       | —                           | —                                                                      | Describes itself as a reimplementation of keepassxc-cli; possible GPL lineage. Avoided.                                                                                                                                                            |

Only `keepass` was reviewed against source. The others are listed so a later review can pick them up.

### `keepass` 0.18.5 source review

- `src/db/open.rs` — `Database::parse` / `Database::get_xml`; wrong key surfaces as `DatabaseKeyError::IncorrectKey` (KDBX 4 header HMAC check in `src/format/kdbx4/parse.rs`).
- `src/db/save.rs` — `save()` only writes `KDB4` versions; KDBX 3.x returns `UnsupportedVersion`.
- `src/format/xml_db/*.rs` — serde-based XML model. Unknown elements are **ignored on read** (serde default), so a save would silently drop them. This is why the guard exists.
- `src/format/xml_db/tags.rs` — writes tags joined with `;` (KeePassXC writes `,`); both split on `,` `;` tab.
- `src/db/types/entry.rs` — `EntryMut::track_changes()` copies the current entry into history; `EntryTrack::edit` updates `LastModificationTime`.
- `src/db/types/history.rs` — history entries are `pub(crate)`; there is no public way to trim history to `HistoryMaxItems`. OxideVault therefore keeps all versions; KeePassXC trims on its next save.
- `src/db/types/value.rs` — protected values are `secrecy::SecretBox` (zeroised on drop).

### Measured against a KeePassXC 2.8.0 vault

Fixture `fixtures/kdbx/interop-sample.kdbx` (KDBX 4.1, written by KeePassXC from `fixtures/xml/interop-sample.xml`):

- Raw comparison flagged two differences, both formatting: tag delimiter (`,` vs `;`) and entries-vs-subgroups write order. The guard now treats those as equivalent, with unit tests.
- After that, the only difference is a `QualityCheck` element the crate writes on every entry where KeePassXC omits the default. Reported as "added", not blocking.
- KDBX 3.1 vaults open read-only.

---

## Analysis

The review selected `keepass` for KDBX 4 writing, its MIT licence and existing data model. The preservation check compares the untouched vault with an in-memory round trip to detect XML changes before editing. Its coverage depends on the comparisons and fixtures exercised.

---

## Recommendation from the review

Use **`keepass` 0.18.5** (MIT), pinned with `=0.18.5`, feature `save_kdbx4`, and gate every save behind OxideVault's preservation guard (`crates/oxidevault-core/src/guard.rs`).

---

## References

- [keepass-rs](https://github.com/sseemayer/keepass-rs) 0.18.5
- [KeePassXC](https://github.com/keepassxreboot/keepassxc) at `2bc4c186808a877226d3ec5bc1ed247d0dccc70e`: `src/format/KdbxXmlReader.cpp`, `src/format/KdbxXmlWriter.cpp`, `src/core/Entry.cpp`
- Sprint brief: [vault-first-slice.md](../specs/900-sprint/01-vault-first-slice/01-vault-first-slice.md) [DES-PRES]

---

## Next Steps

- Upstream: preserve unknown XML elements, and add a public history-trim API.
- Re-run the guard against vaults from KeePassXC GUI with KDBX 4.0 (Argon2) and with custom icons, which the CLI can't produce.
