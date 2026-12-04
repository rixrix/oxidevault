---
afx: true
type: JOURNAL
owner: "@richard-sentino"
created_at: "2026-12-04T23:13:34.000Z"
updated_at: "2026-12-04T23:34:45.000Z"
tags: ["daily-driver", "journal"]
---

# Journal - Daily Driver

<!-- prefix: DD -->

> Quick captures and discussion history for AI-assisted development sessions.

## Captures

---

## Discussions

### DD-D001 - Sprint 02 direction and grand plan

`status:active` `2026-12-04T23:13:34.000Z` `[kickoff, scope, grand-plan]`

**Context**: Owner asked for a grand plan toward full KeePassXC feature compatibility with a more polished UI, room for a browser plugin and other plugins, a short timeframe, careful sub-agent use, phased tasks for lower models, and full end-to-end tests.

**Summary**: KeePassXC is about 115,000 lines of its own C++ (GUI 50,500; core, formats, crypto and keys 30,900; browser and passkeys 8,000); OxideVault had about 1,500. Full feature coverage is spread over S2–S6 in the blueprint. Sprint 02 (`daily-driver`) covers full entry/group management, key files, TOTP, a simple three-pane UI, a command/event service as the extension seam, and end-to-end tests.

**Progress**:

- [x] Analysis of both codebases
- [x] Sprint brief drafted (spec, design, tasks)
- [x] Owner approval of spec, design, tasks _(N2)_
- [x] Phase 0 _(N3)_
- [ ] Phases 1–7

**Decisions**:

- UI is not 1:1 with KeePassXC: functionality and simplicity, with 1:1 data compatibility (owner). Captured as the Compatibility Contract in the spec.
- "Room for plugins" this sprint means an internal command/event service shared by the UI, a future CLI and the browser bridge; loadable third-party plugins are deferred.
- Lead model: Fable 5.2 at medium effort; high requested only for the `service.rs`/`model.rs` interface design. Sub-agents: Sonnet 5.5 for implementation phases, Haiku 5.5 for fixtures/docs; at most three at once.
- A temporary unsigned `OxideVault.app` launcher is built by `scripts/make-dev-app.sh`.

**Notes**:

- **[DD-D001.N1]** **[2026-12-04T23:13:34.000Z]** Findings that shaped the design: KeePassXC recycle bin is created on first delete when enabled, with searching and auto-type disabled; permanent deletes add deleted-object records; each edit appends history then trims to the vault's limits. The `keepass` crate reads XML v1/v2, 32-byte and 64-hex key files, parses only `otpauth` TOTP URLs, and has no public history trim. GPUI offers file pickers, menus, key bindings and a headless test context; `gpui-component` has Sidebar, List, Dialog, ContextMenu, Notification, Tag, Switch and theme switching. `[research]`

- **[DD-D001.N2]** **[2026-12-04T23:25:00.000Z]** Owner approved spec, design and tasks ("Yes, start Phase 0"). Docs moved to `docs/specs/00-blueprint/` and `docs/specs/900-sprint/<NN>-<slug>/` at the owner's request. `[approval, layout]`
- **[DD-D001.N3]** **[2026-12-04T23:34:45.000Z]** Phase 0 done. Vault crate: `VaultService` with `Command`/`Outcome`, data model, per-area modules (stubs return `NotImplemented`), credentials with key-file loading, `UpdateEntry` for all editable data. App: split into a library with one module per area around a shared `Session` entity; file pickers; remembered vault and key-file paths; menu bar and shortcuts. GPUI headless tests work on this toolchain without Xcode. Checks: 21 vault tests, 2 UI tests, clippy clean, KeePassXC round trip 31/31. `[phase-0]`
- **[DD-D001.N4]** **[2026-12-04T23:34:45.000Z]** Design notes from Phase 0: a `session.rs` module was added (not in the original file table) so panes share state without touching each other's files; clipboard handling lives there instead of a separate `clipboard.rs`. ⌘C stays with text fields; Copy Password is ⌘⇧C. `[design]`

**Related Files**: docs/specs/900-sprint/02-daily-driver/02-daily-driver.md, docs/specs/00-blueprint/blueprint.md, scripts/make-dev-app.sh
**Participants**: @richard-sentino

---

## Prompt Captures

### DD-P001 — UI is not a KeePassXC clone

- `type:prompt-capture` `2026-12-04T23:00:00.000Z` `[ui, compatibility, scope]`
- trigger: design-pivot
- triggered-change: Compatibility Contract, [FR-11], [DES-UI], [DES-DEC]
- agent: claude-code
- model: claude-fable-5-2

**User prompt** (verbatim):

> UI shoudn't be 1:1 with keepassxc, we're after of the functionality and simplicity while maintaining 1:1 compability - this will save us time

**Agent reply** (excerpt):

> Compatibility lives in the vault file and the browser-extension protocol, not in the screens, so we can keep those exact and design the UI freely. [...] The sprint needs a written "compatibility contract".

**Outcome**: Compatibility Contract section in the spec; one-editor, three-pane design.

---
