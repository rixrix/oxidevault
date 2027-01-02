---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T02:15:41.930Z"
tags: ["500-desktop-distribution"]
spec: spec.md
---

# Desktop distribution design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Version and build inputs

<!-- @see spec.md [FR-1] [NFR-1] -->

Use the tested revision and account for release tags that add only version metadata. The release planner selects a bump from the changes since the previous release. The normal quality gate and release-specific checks have separate results.

- [release-local.rs](../../../scripts/release-local.rs) — `previous_release` and `plan_release` determine the baseline and next version.
- [title.rs](../../../scripts/title.rs) — Conventional title validation for commits and pull requests.
- [check.rs](../../../scripts/check.rs) — Workspace validation and optional interoperability checks.
- [platform-builds.yml](../../../.github/workflows/platform-builds.yml) — Platform verification jobs and event conditions.

## [DES-PACKAGE] Assemble platform outputs

<!-- @see spec.md [FR-1] [FR-3] -->

Stage the application, resources, licence and notices for the destination platform. Build macOS release and development bundles separately. Keep experimental status visible until platform-specific evidence justifies changing it.

- [mac-bundle.rs](../../../scripts/mac-bundle.rs) — `build` and `install` construct the application bundle. `packages_built_extension_targets_with_matching_version` checks resource staging.
- [package-desktop.rs](../../../scripts/package-desktop.rs) — `bundle`, `installer` and `build_deb` select portable and installed layouts.
- [build.rs](../../../crates/oxidevault-app/build.rs) — Windows version and icon resources for MSVC.
- [Installer](../../../crates/oxidevault-app/packaging/windows/oxidevault.iss), [resource definitions](../../../crates/oxidevault-app/packaging/windows/oxidevault.rc) and [Linux desktop entry](../../../crates/oxidevault-app/packaging/linux/dev.oxidevault.app.desktop) — Platform metadata and launch configuration.
- [downloads.html](../../../docs/downloads.html) — Download and checksum presentation.

## [DES-VERIFY] Check release contents

<!-- @see spec.md [FR-2] [NFR-1] -->

For the local release path, enumerate expected suffixes and recompute each digest. Require the sidecar to name the exact file. A matching hash establishes byte agreement with that manifest. Verify any signature separately before relying on the signer.

- [release-local.rs](../../../scripts/release-local.rs) — `verify` checks package pairs before `publish` assembles assets.
- [publish-desktop.yml](../../../.github/workflows/publish-desktop.yml) — Hosted preparation, package validation and publication conditions.

## [DES-TRACE] Source references

<!-- @see spec.md [NFR-2] -->

The [standalone reference check](../../../scripts/check-specs.rs) reads the feature tables and design headings in the working tree. It checks tracked source headers, resolves each annotated path and ID, and rejects duplicate definitions. Reviewers verify that a valid ID actually describes the behaviour. The check runs independently of packaging.

- [check-specs.rs](../../../scripts/check-specs.rs) — `references` checks both document types. `rejects_unknown_documents_and_misplaced_ids` covers missing files, unknown IDs and incomplete headers.

## Related files

| Area | Files |
| --- | --- |
| Local checks | [commit-msg](../../../.githooks/commit-msg), [pre-commit](../../../.githooks/pre-commit), [pre-push](../../../.githooks/pre-push) |
| Contributor workflows | [check-tools/action.yml](../../../.github/actions/check-tools/action.yml), [coverage.yml](../../../.github/workflows/coverage.yml), [pull-request.yml](../../../.github/workflows/pull-request.yml) |
| Release workflows | [checkout-release-candidate/action.yml](../../../.github/actions/checkout-release-candidate/action.yml), [release-experimental.yml](../../../.github/workflows/release-experimental.yml), [release-macos.yml](../../../.github/workflows/release-macos.yml) |
