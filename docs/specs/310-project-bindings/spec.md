---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:28.000Z"
updated_at: "2027-01-02T03:53:59.847Z"
tags: ["310-project-bindings"]
---

# Project bindings

## References

[Technical design](design.md) · [Preview limits](../../../README.md#status-of-local-access) · [Feature index](../README.md) · [Threat model](../../security/threat-model.md)

## Problem Statement

In the Apple silicon macOS development preview, a project template names the values a command needs. The user chooses the corresponding vault entries and fields on the desktop. These mappings are independent of both [client pairing](../300-local-access/spec.md) and [permission to run](../320-approvals/spec.md). Production builds disable Local Access.

## User Stories

### Primary Users

Developers who manage vault bindings across folders, environments and linked Git checkouts.

### Stories

- As a project author, I want to describe a required key by alias so I can share the template without its vault value.
- As a developer, I want to review a proposed copy of bindings so I can reuse the mapping and decide separately whether a command may run in the new checkout.

## Requirements

### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | Read the unnamed environment from `.env.oxidevault` and each named environment from its own `.env.oxidevault.<name>`. Accept UTF-8 assignments with whole-value aliases or literal text. Reject invalid, duplicate and reserved keys. Return key names, purposes and states without literal values or field contents. | Must Have |
| FR-2 | An enrolled terminal may ask to add a folder. Show the destination and environment on the desktop before reading a new project template. Confirming adds that scope. Declining suppresses an immediate repeat from the same pairing for that scope. | Must Have |
| FR-3 | Bind an alias to an eligible entry and field in the active vault for one folder and environment. Recheck folder identity before saving. Show missing and obsolete mappings for correction. Pause a project without discarding its mappings. Remove a project and its bindings together. | Must Have |
| FR-4 | Offer to copy run bindings to a linked checkout only from one matching enrolled source. Require a second desktop decision. Copy references only. A declined or failed copy leaves the destination added and available for manual setup. | Must Have |
| FR-5 | Recheck the folder, environment, template, executable and binding scope when preparing and releasing a run. Refuse a stale plan. Require independent command approvals for different checkouts even when the bindings match. | Must Have |

### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Bound file reads and displayed metadata. Keep entry values out of template errors, alias listings, Git labels and copy previews. Treat branch names and same-account Git metadata as context only. | At most 65,536 template bytes, 128 assignments and 256 bytes per purpose. No field values in previews. |

## Acceptance Criteria

Use the [synthetic walkthrough](../../../fixtures/local-access/README.md) in an isolated development profile.

- [ ] Use a disposable folder with `API_TOKEN={{api}}` in the unnamed template. Add another template for the name `default`. Bind only the first and check that the second still needs its own mapping.
- [ ] Decline a new folder. A repeat during the quiet period should receive a remaining wait without a second card. After that period, add it and reopen the project to check persistence.
- [ ] Replace the selected directory before saving a binding. Verify that the desktop refuses the stale selection. Open the intended directory again, bind the alias and confirm the ready state.
- [ ] In a linked checkout, decline the separate copy offer and verify the project survives with no copied mapping. Repeat with a fresh destination and one matching source. After approval, verify mappings on reopen and a fresh command decision in the destination.
- [ ] Change the template while a run waits. The old plan must release nothing. Restore the intended template and submit a fresh request. Remove the project and confirm the other checkout remains usable.
- [ ] Check that `describe` shows the purpose and state of the bound alias without the synthetic value. Reject a template over the byte limit and repeat with a valid file.

## Non-Goals (Out of Scope)

A copy excludes workflow destinations and timed approvals. A binding cannot freeze the command’s dependencies or working files.

## Open Questions

None recorded for project bindings.

## Dependencies

The desktop uses [Local Access](../300-local-access/design.md) storage for enrolled projects. Copy offers also require verifiable Git worktree metadata.
