# Third-party attribution review

## Packaging review for 1.0.0

The [macOS bundler](../../scripts/mac-bundle.rs) stages `LICENSE` and `THIRD_PARTY_NOTICES.txt` in the release resources. The [desktop packager](../../scripts/package-desktop.rs) stages notices for portable downloads and Debian packages. The [release workflow](../../.github/workflows/publish-desktop.yml) checks package integrity. That check cannot determine whether the notices cover every distributed component.

The [notices header](../../THIRD_PARTY_NOTICES.txt) lists Linux x86-64, while the [release](https://github.com/rixrix/oxidevault/releases/tag/v1.0.0) also ships Linux ARM64. Compare that target with the actual shipped components before claiming full coverage. Review the bundled extension dependencies and the Windows installer separately. Preserve the outstanding licence and provenance questions below until each has evidence.

## Original review

Reviewed 2026-12-05 against OxideVault v0.1.1 and its locked dependency graph. The review covers tracked source, documentation, comments, synthetic fixtures, visual assets and release archives.

## Findings

- Phosphor icons are embedded in the app. Their MIT notice is tracked in source and included in the release notices. The GPUI asset dependency also contains Lucide and Feather-derived icon licences, which are included in the notices.
- The v0.1.0 and v0.1.1 binary archives initially omitted third-party notices. They were repackaged after the maintainer approved replacement. Executable bytes stay the same, while archive checksums change.
- The objc2 project's licence notes say its bindings are derived from Apple SDKs and describe uncertainty about redistribution under Apple's Xcode licence. The macOS dependency graph includes objc2. The maintainer elected to leave releases available while this is reviewed. The pinned upstream licence notes are included in the third-party notices. See also the [objc2 licence notes](https://github.com/madsmtm/objc2/blob/b4167b582b2f75f9a1be75495c41b765344fd03c/LICENSE.md) and the [Xcode licence](https://www.apple.com/legal/sla/docs/xcode.pdf).
- The locked dependency graph includes MPL-2.0 components. Review their distribution obligations and source availability for each target before declaring the licence audit complete.
- Cargo-about used standard licence text and package authors where no crate-specific licence text was available. Additional lookups retrieved upstream licence files at recorded revisions for 76 package versions. The remaining versions without an individually verified upstream licence file are `constant_time_eq 0.6.2`, `dunce 1.0.5`, `block-modes 0.9.1`, `mac 0.1.1`, `pathfinder_geometry 0.5.1`, `seahash 4.1.0`, `zune-inflate 0.2.54` and `dwrote 0.11.5`. Obtain and review their notices and confirm whether each is distributed in each target.
- The word list is described in its source comment as written for this project. The maintainer supplied the screenshots and brand assets. Their complete provenance was not independently established in this review.

## Checks performed

- Inspected repository licence and attribution references, the Phosphor licence, the GPUI asset licence, fixture descriptions and release archive contents.
- Scanned against the local KeePassXC source for exact normalized four-line code blocks and exact 18-word passages in documentation and text fixtures. Neither scan found a match. These limited similarity checks do not prove original authorship.
- Used cargo-about 0.9.3 against Cargo.lock and target graphs for macOS arm64, macOS x86-64, Linux x86-64 and Windows x86-64. The [third-party notices](../../THIRD_PARTY_NOTICES.txt) include collected licence texts and upstream source links.
- Verified executable hashes before and after repackaging. Regenerate and review notices when dependencies change.

This review records the available evidence and outstanding questions. It does not establish legal clearance for distribution.
