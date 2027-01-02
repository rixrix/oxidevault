---
afx: true
type: SPEC
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:14:28.000Z"
updated_at: "2027-01-02T02:19:16.937Z"
tags: ["310-project-bindings"]
---

# Project bindings

In the Apple silicon macOS development preview, a project template names the values a command needs. The user chooses the corresponding vault entries and fields on the desktop. These mappings are independent of both [client pairing](../300-local-access/spec.md) and [permission to run](../320-approvals/spec.md). Production builds disable Local Access.

[Technical design](design.md) · [Preview limits](../../../README.md#status-of-local-access) · [Feature index](../README.md) · [Threat model](../../security/threat-model.md)

## Requirements

| ID | Behaviour |
| --- | --- |
| FR-1 | Read the unnamed environment from `.env.oxidevault` and each named environment from its own `.env.oxidevault.<name>`. Accept UTF-8 assignments with whole-value aliases or literal text. Reject invalid, duplicate and reserved keys. Return key names, purposes and states without literal values or field contents. |
| FR-2 | An enrolled terminal may ask to add a folder. Show the destination and environment on the desktop before reading a new project template. Confirming adds that scope. Declining suppresses an immediate repeat from the same pairing for that scope. |
| FR-3 | Bind an alias to an eligible entry and field in the active vault for one folder and environment. Recheck folder identity before saving. Show missing and obsolete mappings for correction. Pause a project without discarding its mappings. Remove a project and its bindings together. |
| FR-4 | Offer to copy run bindings to a linked checkout only from one matching enrolled source. Require a second desktop decision. Copy references only. A declined or failed copy leaves the destination added and available for manual setup. |
| FR-5 | Recheck the folder, environment, template, executable and binding scope when preparing and releasing a run. Refuse a stale plan. Require independent command approvals for different checkouts even when the bindings match. |
| NFR-1 | Bound file reads and displayed metadata. Keep entry values out of template errors, alias listings, Git labels and copy previews. Treat branch names and same-account Git metadata as context only. |

## Acceptance criteria

Use the [synthetic walkthrough](../../../fixtures/local-access/README.md) in an isolated development profile.

1. Use a disposable folder with `API_TOKEN={{api}}` in the unnamed template. Add another template for the name `default`. Bind only the first and check that the second still needs its own mapping.
2. Decline a new folder. A repeat during the quiet period should receive a remaining wait without a second card. After that period, add it and reopen the project to check persistence.
3. Replace the selected directory before saving a binding. Verify that the desktop refuses the stale selection. Open the intended directory again, bind the alias and confirm the ready state.
4. In a linked checkout, decline the separate copy offer and verify the project survives with no copied mapping. Repeat with a fresh destination and one matching source. After approval, verify mappings on reopen and a fresh command decision in the destination.
5. Change the template while a run waits. The old plan must release nothing. Restore the intended template and submit a fresh request. Remove the project and confirm the other checkout remains usable.
