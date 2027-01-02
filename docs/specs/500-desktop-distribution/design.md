---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:15:41.930Z"
updated_at: "2027-01-02T03:50:45.709Z"
tags: ["500-desktop-distribution"]
spec: spec.md
---

# Desktop distribution design

[Requirements](spec.md) · [Feature index](../README.md)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [NFR-1] -->

Use the tested revision and account for release tags that add only version metadata. The release planner selects a bump from the changes since the previous release. The normal quality gate and release-specific checks have separate results.

- [release-local.rs](../../../scripts/release-local.rs) — `previous_release` and `plan_release` determine the baseline and next version.
- [title.rs](../../../scripts/title.rs) — Conventional title validation for commits and pull requests.
- [check.rs](../../../scripts/check.rs) — Workspace validation and optional interoperability checks.
- [platform-builds.yml](../../../.github/workflows/platform-builds.yml) — Platform verification jobs and event conditions.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] -->

Planning chooses a revision and version. Platform jobs build the individual archives or installers. The publication step checks the assembled set before making it available. The [release guide](../../agents/testing.md) distinguishes hosted and local operation.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-1] [FR-3] -->

The download page groups artifacts by operating system. The file name distinguishes processor and package type. The [first launch instructions](../../../README.md#getting-started) describe platform prompts and the experimental builds.

## [DES-DEC] Key Decisions

<!-- @see spec.md [NFR-1] -->

The local planner considers breaking changes first, then features, then fixes and performance changes. It returns no plan if no commit qualifies. This keeps editorial changes from moving the desktop version.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-2] -->

A release plan pairs the next tag with the previous release if one exists. Each expected package name combines the product, version and platform suffix. The matching `.sha256` file carries its digest and exact file name. The combined manifest is `SHA256SUMS.txt`.

## [DES-API] API Contracts

<!-- @see spec.md [FR-2] [NFR-1] -->

The local coordinator previews with `plan`, stages per-platform outputs with `build`, then runs `assemble` and `verify` for a tag and directory. Publication rechecks the tag, release mode and assets. An already published tag ends the operation.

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

The [standalone reference check](../../../scripts/check-specs.rs) reads the feature tables and design headings in the working tree. It checks the order of required spec and design headings, rejects unanchored design sections, and verifies the task and journal types and absence of lifecycle status. It also checks tracked source headers, resolves each annotated path and ID, and rejects duplicate definitions. Reviewers verify that a valid ID actually describes the behaviour. The check runs independently of packaging.

- [check-specs.rs](../../../scripts/check-specs.rs) — `references` checks both document types. `rejects_unknown_documents_and_misplaced_ids` covers unknown paths, misplaced IDs and incomplete headers. `rejects_incomplete_feature_templates` covers heading order, missing anchors and malformed companion metadata.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [NFR-1] -->

| Area | Files |
| --- | --- |
| Local checks | [commit-msg](../../../.githooks/commit-msg), [pre-commit](../../../.githooks/pre-commit), [pre-push](../../../.githooks/pre-push) |
| Contributor workflows | [check-tools/action.yml](../../../.github/actions/check-tools/action.yml), [coverage.yml](../../../.github/workflows/coverage.yml), [pull-request.yml](../../../.github/workflows/pull-request.yml) |
| Release workflows | [checkout-release-candidate/action.yml](../../../.github/actions/checkout-release-candidate/action.yml), [release-experimental.yml](../../../.github/workflows/release-experimental.yml), [release-macos.yml](../../../.github/workflows/release-macos.yml) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [NFR-1] -->

The local path uses Git, git-cliff, cargo-edit and the GitHub CLI. Each package builder needs its platform tools and the locked workspace. See the [coordinator instructions](../../agents/testing.md) for tool versions.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-2] [FR-3] -->

Check the downloaded bytes against a trusted manifest. The local publisher can sign the manifest when configured. Verify the signing key independently. Desktop releases keep the [Local Access preview](../300-local-access/spec.md) disabled.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-2] -->

The verifier rejects a missing package or sidecar, a wrong digest, a different file name or trailing fields. Correct the staged set and verify again before publishing. Do not substitute a similarly named file from an earlier version.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [NFR-2] -->

Check the complete set, then omit a file and change one sidecar in separate disposable copies. Both must fail verification. Test install, launch, version and synthetic vault reopen independently. Exercise the source checker with both valid and broken references.

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] [FR-3] [NFR-1] -->

Distinguish a fresh installation from replacing a prior version. For an upgrade, record both versions, keep a separate synthetic vault copy and reopen after restart. Report platform-specific results without extending them to the other packages.
