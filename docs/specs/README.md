# OxideVault feature specifications

Start with the [blueprint](00-blueprint/blueprint.md) for the product boundaries. Use the feature pages to follow a behaviour from its requirements to its implementation and tests. The baseline is [desktop 1.0.0](https://github.com/rixrix/oxidevault/releases/tag/v1.0.0). A draft records observed behaviour and still needs review.

The [desktop downloads](../../README.md#getting-started) keep Local Access disabled. The preview pages describe Apple silicon macOS development builds. Consult the [platform limits](../../README.md#status-of-local-access) before relying on them.

| Feature | Requirements | Implementation |
| --- | --- | --- |
| 100 · Vault lifecycle | [Spec](100-vault-lifecycle/spec.md) | [Design](100-vault-lifecycle/design.md) |
| 110 · KDBX storage and recovery | [Spec](110-kdbx-storage/spec.md) | [Design](110-kdbx-storage/design.md) |
| 120 · Entries, groups and history | [Spec](120-entries/spec.md) | [Design](120-entries/design.md) |
| 130 · Generated credentials, TOTP and passkey storage | [Spec](130-generation-and-totp/spec.md) | [Design](130-generation-and-totp/design.md) |
| 140 · Import and export | [Spec](140-import-export/spec.md) | [Design](140-import-export/design.md) |
| 150 · Vault health | [Spec](150-vault-health/spec.md) | [Design](150-vault-health/design.md) |
| 200 · Desktop shell | [Spec](200-desktop-shell/spec.md) | [Design](200-desktop-shell/design.md) |
| 210 · Search and navigation | [Spec](210-search-and-navigation/spec.md) | [Design](210-search-and-navigation/design.md) |
| 220 · Preferences | [Spec](220-preferences/spec.md) | [Design](220-preferences/design.md) |
| 230 · Session safeguards | [Spec](230-session-safeguards/spec.md) | [Design](230-session-safeguards/design.md) |
| 300 · Local Access (preview) | [Spec](300-local-access/spec.md) | [Design](300-local-access/design.md) |
| 310 · Project bindings (preview) | [Spec](310-project-bindings/spec.md) | [Design](310-project-bindings/design.md) |
| 320 · Approvals (preview) | [Spec](320-approvals/spec.md) | [Design](320-approvals/design.md) |
| 400 · CLI and terminal (preview) | [Spec](400-cli-and-terminal/spec.md) | [Design](400-cli-and-terminal/design.md) |
| 410 · Coding agent tools (preview) | [Spec](410-agent-tools/spec.md) | [Design](410-agent-tools/design.md) |
| 420 · Git credential helper (preview) | [Spec](420-git-helper/spec.md) | [Design](420-git-helper/design.md) |
| 430 · Browser fill (preview) | [Spec](430-browser-fill/spec.md) | [Design](430-browser-fill/design.md) |
| 500 · Desktop distribution | [Spec](500-desktop-distribution/spec.md) | [Design](500-desktop-distribution/design.md) |

## Following a change

For example, start with [storage requirements](110-kdbx-storage/spec.md) for a conflict during save. The [recovery design](110-kdbx-storage/design.md#des-recovery-publish-a-separate-copy) points to the writer and its tests. The corresponding code comments use repository-relative paths and stable IDs.

The folder number identifies the feature across releases. Resolve an ID within its file. Keep existing IDs when changing wording, and assign new IDs for new requirements. The [contributor guide](../../CONTRIBUTING.md) and [reference rules](../agents/sprints.md) describe how to update a feature. Each feature includes empty task and journal templates for AFX compatibility. Use [GitHub Issues](https://github.com/rixrix/oxidevault/issues) for current work.

[Published sprint records](900-sprint/) describe earlier decisions and retain their original links. For the behaviour of an earlier release, consult its Git tag.
