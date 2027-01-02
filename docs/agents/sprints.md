# Feature specifications and source references

[Product blueprint](../specs/00-blueprint/blueprint.md) · [Feature index](../specs/README.md) · [Contributing](../../CONTRIBUTING.md)

## Find the owner

Start from the outcome in the GitHub issue. Use the index to find the feature that owns the behaviour. Check the applicable release, development build and platform. Read the requirement and the corresponding design section, then inspect the named implementation and tests at the revision you intend to change.

The [published sprints](../specs/900-sprint/) retain their original names and historical IDs. Earlier tags describe earlier behaviour. Active feature folders are listed in [the AFX configuration](../../.afx.yaml). Keep GitHub Issues and Projects as the public work queue and scheduling tools.

## Change a feature

1. State the affected feature IDs, the intended result and a case that would disprove it. Name a writer for each touched file. Coordinate edits to shared modules, feature boundaries and the index.
2. Update `spec.md` for observable behaviour, supported configurations, failure handling and acceptance examples. Label limitations precisely. A passing headless test cannot establish native or attended acceptance.
3. Update `design.md` for component boundaries, state transitions, failure and recovery, and the paths and symbols that implement and test each decision. Link shared behaviour to its owning feature. Reference an ADR for consequential decisions.
4. Change implementation and tests with the affected documentation in the same PR. For a refactor, check renamed paths and functions even when the behaviour is unchanged. For a documentation correction, compare claims with the implementation and existing evidence.
5. Run the reference check and the [required repository checks](testing.md). In the PR, link the issue, identify the reviewed revision, describe the result and call out any remaining gaps. Have a reviewer follow the links in both directions and check that the cited behaviours match.

## Create a feature folder

Choose a free number in the closest group. Keep the number and path stable. Update the feature index, AFX feature list and prefix map. Update the blueprint if product scope, architecture or delivery phases change.

| File | Contents |
| --- | --- |
| `spec.md` | AFX type `SPEC`. Include the eight standard sections. Give functional and non-functional requirements separate tables with stable IDs and observable acceptance criteria. |
| `design.md` | AFX type `DESIGN` with `spec: spec.md`. Keep all twelve standard design sections, stable IDs on every second-level heading, requirement links and implementation and test paths. |
| `tasks.md` | AFX type `TASKS` with links to the spec and design and a heading. Leave the task list empty. |
| `journal.md` | AFX type `JOURNAL` with the feature prefix and empty Captures and Discussions sections. Leave the template empty. |

A Must Have priority describes the behaviour required within the stated scope of that feature. Preview requirements apply only to the preview. Only the spec and design carry lifecycle status. The task and journal templates preserve the AFX folder structure. Use GitHub Issues and pull requests for work history. An empty task list cannot establish task coverage or execution.

Use a real UTC creation time, update the modification time when content changes and keep IDs stable across revisions. A feature can evolve after approval. Use Draft for unreviewed changes and obtain maintainer approval before marking a revision Approved. Keep release status and document review status separate.

## Trace behaviour

For example, [storage](../specs/110-kdbx-storage/spec.md) defines what happens if another writer has changed a vault. The [save design](../specs/110-kdbx-storage/design.md#des-save-replace-a-verified-file) explains the check before replacement. In the design file, place the requirement mapping below its heading.

```markdown
## [DES-SAVE] Replace a verified file

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->
```

In source files, use repository-root paths, one target per line, and an individual bracketed ID for each applicable requirement or decision. This example belongs with the [save operation](../../crates/oxidevault-core/src/vault.rs) and the [conflict regression](../../crates/oxidevault-core/tests/roundtrip.rs).

```rust
// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
```

Include a requirement and a design reference in the first 40 lines of each source or test file, after any interpreter line. Use the language's comment syntax. Place precise references next to functions, tests, types and non-obvious decision points named by the design. Avoid repeating an unrelated module reference on every helper. Leave generated files, embedded output text, snapshots, binaries and data fixtures unchanged.

From the repository root, run `rust-script scripts/check-specs.rs` and search for the feature path with `git grep -n 'docs/specs/110-kdbx-storage/'`. The standalone checker reads the working tree for tracked source files and scans feature folders on disk. Stage new source files before the final check. It verifies required spec and design headings in order, checks the companion file types and absence of lifecycle status, and resolves ID definitions, design coverage and source references. It does not replace full AFX validation or review. Check semantic accuracy and links to individual functions during review. Markdown lint checks relative paths. No hosted service is required.

## Source attribution

The first line of each application crate root and the browser background entry point carries a searchable source comment. `OVLT` is the four-letter project mark and `4F564C54` is its ASCII encoding in hexadecimal. Use the same comment when adding another first-party entry point. Keep it out of runtime constants, generated output, vault data and wire formats.

```sh
git grep -nF 'OVLT-4F564C54' -- crates extensions/browser
```

The marker helps locate related source. It can be copied or removed. Use commit history and the [licence](../../LICENSE) for provenance and attribution.
