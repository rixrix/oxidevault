---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["500-desktop-distribution"]
---

# Desktop distribution

## References

[Design](design.md) · [Feature index](../README.md) · [Download instructions](../../../README.md#getting-started) · [Release workflow](../../agents/testing.md)

## Problem Statement

A download must match the user's platform and the advertised version. A missing package or a checksum for a different file can make a release unusable. Desktop 1.0.0 ships a universal macOS disk image. Windows x64 and Linux x64 and ARM64 packages are experimental.

## User Stories

### Primary Users

People installing the desktop app, maintainers assembling a release and contributors checking the source.

### Stories

- As a desktop user, I want to identify the correct package and compare its checksum before opening it.
- As a maintainer, I want to catch incomplete package sets while the release is still a draft.
- As a contributor, I want to check references locally so a renamed file cannot silently break the path from code to requirements.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Provide a universal macOS DMG, a Windows installer and portable ZIP, and a Debian package and portable archive per supported Linux architecture. Keep the version and architecture clear in the package name. | Must Have |
| FR-2 | Publish checksums with the packages. Stop packaging or publication on missing expected files or a mismatch. Distinguish integrity checks from proof of publisher identity. | Must Have |
| FR-3 | Keep development-only Local Access disabled in desktop releases. Treat launching an installer, changing a version and reopening a vault as separate verification steps. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Select release versions from qualifying history. Keep documentation-only changes from triggering a version increment by themselves. Distinguish a tagged release from its source commit. | No new version for a documentation-only change. |
| NFR-2 | A contributor can verify source links to product requirements and design decisions locally with Git and Rust, without a hosted service. | Reject unknown paths and undefined IDs in tracked source annotations. |

## Acceptance Criteria

- [ ] For a candidate, enumerate all seven desktop packages and compare each file name and hash with the manifest. A missing package or mismatched sidecar must prevent publication.
- [ ] On a matching disposable desktop, install or unpack, confirm the reported version and open a synthetic vault. Save, restart and reopen. Record the exact OS, architecture and package before claiming coverage.
- [ ] Verify an upgrade separately with two installed versions. A packaging job alone cannot establish upgrade behaviour.
- [ ] Run the reference checker on a disposable checkout. Replace a valid requirement ID with an unknown ID. Require failure, then restore it and require a pass.

## Non-Goals (Out of Scope)

Publishing a package does not enable development-only Local Access. A valid checksum alone makes no claim about signer identity or successful installation.

## Open Questions

Which experimental packages have been through a native upgrade and reopen on the same machine? Report results per version, operating system and architecture. Leave untested combinations unverified.

## Dependencies

Release planning uses [commit conventions](../../agents/git.md) and Git history. Packaging relies on platform toolchains, the [desktop shell](../200-desktop-shell/spec.md) and the versioned [browser assets](../430-browser-fill/spec.md). Verification requires the package list and matching checksums.
