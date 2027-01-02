---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T02:15:41.930Z"
tags: ["500-desktop-distribution"]
---

# Desktop distribution

Desktop 1.0.0 ships a universal macOS disk image. Windows x64 and Linux x64 and ARM64 builds are experimental. See the [download instructions](../../../README.md#getting-started) for platform-specific first launch steps.

[Design](design.md) · [Feature index](../README.md)

## Requirements

| ID | Requirement |
| --- | --- |
| FR-1 | Provide a universal macOS DMG, a Windows installer and portable ZIP, and a Debian package and portable archive per supported Linux architecture. Keep the version and architecture clear in the package name. |
| FR-2 | Publish checksums with the packages. Stop packaging or publication on missing expected files or a mismatch. Distinguish integrity checks from proof of publisher identity. |
| FR-3 | Keep development-only Local Access disabled in desktop releases. Treat launching an installer, changing a version and reopening a vault as separate verification steps. |
| NFR-1 | Select release versions from qualifying history. Keep documentation-only changes from triggering a version increment by themselves. Distinguish a tagged release from its source commit. |
| NFR-2 | A contributor can verify source links to product requirements and design decisions locally with Git and Rust, without a hosted service. |

## Acceptance examples

- For a candidate, enumerate all seven desktop packages and compare each file name and hash with the manifest. A missing package or mismatched sidecar must prevent publication.
- On a matching disposable desktop, install or unpack, confirm the reported version and open a synthetic vault. Save, restart and reopen. Record the exact OS, architecture and package before claiming coverage.
- Verify an upgrade separately with two installed versions. A packaging job alone cannot establish upgrade behaviour.
