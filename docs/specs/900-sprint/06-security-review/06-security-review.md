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

> **Format**: Single-document SDD. Draft backlog taken from a security-review brief of 2026-12-05; design and tasks are written once the scope is approved.
> The items that could be done straight away are Phase 5 of [04-import-and-settings](../04-import-and-settings/04-import-and-settings.md).

---

<!-- SPRINT-SECTION-START: SPEC -->

## References

- **Blueprint**: [blueprint](../../00-blueprint/blueprint.md)
- **Library review**: [KDBX library review](../../../research/res-kdbx-library-review.md)

---

## 1. Spec

### Problem Statement

OxideVault's cryptography and KDBX parsing come from the `keepass` crate; OxideVault wraps it with a preservation guard and a verified save. Nobody has reviewed that crate's cryptographic paths for this project, there is no fuzzing, and several hardening measures need tooling or decisions that Sprint 04 Phase 5 does not cover.

### Facts this sprint starts from

- There is no native file format and no account system, and none is planned. KDBX stays the only format.
- Vault contents are encrypted, never hashed; the master key is derived with the function and parameters stored in the vault's header.
- The master credentials are held in zeroising memory while a vault is unlocked, because the library needs them to re-encrypt on save. They are never written to disk.
- KDBX 4.0 vaults are saved as 4.1 (the library can't write 4.0). Phase 5 of Sprint 04 makes that visible.
- The UI toolkit (`gpui-pre`, `gpui-pre-platform`, `gpui-component`) is a deliberate choice and is treated as trusted; it is pinned to exact versions and is not in scope for review here.

### Candidates

| ID   | Item                                                                                                                                                                                                                                     | Needs                                                           | Notes                                                                                                    |
| ---- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| S-1  | Review of the `keepass` crate's cryptographic paths: composite key, AES-KDF and Argon2 parameters, header and block HMAC checked before use, cipher and IV handling, inner stream cipher, random number source, constant-time comparison | Manual review                                                   | Read-only report with findings by severity. Fixes go upstream, or into a fork only if that is decided.   |
| S-2  | Fuzzing of KDBX parsing and of the import parsers (JSON, zip, CSV)                                                                                                                                                                       | A nightly Rust toolchain, or a property-testing crate on stable | To be decided                                                                                            |
| S-3  | Dependency advisories and licences checked on every gate run                                                                                                                                                                             | `cargo-audit` or `cargo-deny` installed                         | Install approval pending                                                                                 |
| S-4  | Verify the hash in XML key files and reject unsupported key-file versions                                                                                                                                                                | Upstream change or fork                                         | Today a tampered key file reads as "wrong password"                                                      |
| S-5  | File locking and behaviour when two apps have the same vault open                                                                                                                                                                        | Design                                                          | Today the save refuses if the file changed                                                               |
| S-6  | macOS hardening: secure input for password fields, window excluded from screen capture, clipboard entries marked concealed, no core dumps                                                                                                | Platform APIs beyond the toolkit's surface                      | May need small platform-specific code; `unsafe` is forbidden in this workspace, so this needs a decision |
| S-7  | Configurable clipboard and lock timeouts, lock on sleep and screen lock                                                                                                                                                                  | —                                                               | Already in the Sprint 05 draft (G-14)                                                                    |
| S-8  | KDBX 4.0 written as 4.0                                                                                                                                                                                                                  | Upstream change or fork                                         | Removes the 4.0 to 4.1 change entirely                                                                   |
| S-9  | Hardware-key (challenge-response) unlock                                                                                                                                                                                                 | Hardware to test with                                           | The library has a feature for it                                                                         |
| S-10 | An independent professional audit                                                                                                                                                                                                        | Budget                                                          | An AI-assisted review does not replace this                                                              |

### Rules carried from the brief

- No home-made cryptography, no hard-coded keys, fixed salts or reused nonces.
- Never change a vault's key derivation or format without telling the user.
- No secret material in logs, crash reports or error messages; no plaintext secrets on disk.
- Compatibility comes first: nothing here may stop an existing `.kdbx` file from opening.

### Non-Goals (Out of Scope)

- A native file format, cloud accounts or sync.
- Reviewing the UI toolkit's provenance (see above).

### Open Questions

| #   | Question                                                      | Status | Blocking | Resolution |
| --- | ------------------------------------------------------------- | ------ | -------- | ---------- |
| 1   | Which candidates, and in what order?                          | Open   | Yes      | -          |
| 2   | Fuzzing route: nightly toolchain or property tests on stable? | Open   | For S-2  | -          |
| 3   | May `cargo-audit` or `cargo-deny` be installed?               | Open   | For S-3  | -          |

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

Written after the scope is approved.

<!-- SPRINT-SECTION-END: DESIGN -->

---

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

Written after the design is approved.

<!-- SPRINT-SECTION-END: TASKS -->

---

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in 06-security-review.md. Do not add content below it. -->

| Date | Task | Action | Files Modified | Agent | Human |
| ---- | ---- | ------ | -------------- | ----- | ----- |

<!-- SPRINT-SECTION-END: SESSIONS -->
