---
afx: true
type: SPRINT
status: Draft
owner: "@richard-sentino"
version: "0.1"
created_at: "2026-12-05T04:04:02.000Z"
updated_at: "2026-12-05T04:31:00.000Z"
tags: ["06-security-review", "sprint"]
approval:
  spec: Draft # awaiting scope selection
  design: Draft # gated on spec: Approved
  tasks: Draft # gated on design: Approved
---

# Security Review — Sprint Brief (Sprint 06, draft)

> Historical draft from 5 December 2026. The candidate IDs below preserve the original discussion. No scope or delivery date was approved in this document. Use [GitHub Issues](https://github.com/rixrix/oxidevault/issues) and [Projects](https://github.com/rixrix/oxidevault/projects) for current work. Report vulnerabilities through the [security policy](../../../../SECURITY.md).

---

<!-- SPRINT-SECTION-START: SPEC -->

## References

- **Blueprint**: [blueprint](../../00-blueprint/blueprint.md)
- **Library review**: [KDBX library review](../../../research/res-kdbx-library-review.md)

---

## 1. Spec

### Problem Statement

OxideVault's cryptography and KDBX parsing come from the `keepass` crate; OxideVault wraps it with a preservation guard and a verified save. The draft identified questions about review coverage, fuzzing and dependencies. See the [threat model](../../../security/threat-model.md) for current assumptions.

### Facts this sprint starts from

- The app uses KDBX and requires no account.
- Vault contents are encrypted. The master key is derived with the function and parameters stored in the vault's header.
- The master credentials are held in zeroising memory while a vault is unlocked, because the library needs them to re-encrypt on save. Copies can remain in memory or operating system storage.
- KDBX 4.0 vaults are saved as 4.1 (the library can't write 4.0). The app displays this conversion when opening the vault.
- The UI toolkit (`gpui-pre`, `gpui-pre-platform`, `gpui-component`) is a deliberate choice and is treated as trusted; it is pinned to exact versions and is not in scope for review here.

### Historical references

The [original draft](https://github.com/rixrix/oxidevault/blob/v0.2.0/docs/specs/900-sprint/06-security-review/06-security-review.md) records the rationale and open questions behind these identifiers.

| ID | Review topic |
| --- | --- |
| S-1 | Cryptographic paths in the KDBX library |
| S-2 | Parser fuzzing and property tests |
| S-3 | Dependency advisories and licences |
| S-4 | XML key-file validation |
| S-5 | Concurrent writers and file locking |
| S-6 | macOS input, screen capture, clipboard and crash dumps |
| S-7 | Clipboard and lock timing |
| S-8 | KDBX 4.0 write compatibility |
| S-9 | Hardware challenge-response credentials |
| S-10 | Independent assessment |

See the [security checklist](../../../security/crypto-checklist.md) for change review.

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

No approved design in this draft.

<!-- SPRINT-SECTION-END: DESIGN -->

---

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

Track work in GitHub Issues.

<!-- SPRINT-SECTION-END: TASKS -->

---

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in 06-security-review.md. Do not add content below it. -->

| Date | Task | Action | Files Modified | Agent | Human |
| ---- | ---- | ------ | -------------- | ----- | ----- |

<!-- SPRINT-SECTION-END: SESSIONS -->
