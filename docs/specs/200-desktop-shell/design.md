---
afx: true
type: DESIGN
status: Draft
owner: "@rixrix"
version: "1.0"
created_at: "2027-01-02T02:13:18.000Z"
updated_at: "2027-01-02T03:52:10.744Z"
tags: ["200-desktop-shell"]
spec: spec.md
---

# Desktop shell — Design

[Requirements](spec.md) · [Feature index](../README.md) · [Desktop 1.0.0](../00-blueprint/blueprint.md#desktop-100)

## [DES-OVR] Overview

<!-- @see spec.md [FR-1] [FR-3] -->

[main](../../../crates/oxidevault-app/src/main.rs) handles help before starting GPUI. The [root view](../../../crates/oxidevault-app/src/app.rs) switches between unlock and an unlocked [shell](../../../crates/oxidevault-app/src/shell.rs). The [session](../../../crates/oxidevault-app/src/session.rs) holds the core service. Its `reload` requests list, tree, tags and detail via commands. If the selected entry no longer resolves, the selection clears. Views never open the vault file directly.

## [DES-ARCH] Architecture

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] -->

The shell owns the sidebar, list, detail, dialogs, palette and generator. Each view shares the same session. The shell observes session changes and handles requests from the list or palette to focus the detail pane.

## [DES-UI] User Interface & UX

<!-- @see spec.md [FR-2] [FR-3] [NFR-1] -->

The sidebar selects a scope, the list selects an entry and detail presents its fields or editor. Scrollbar drags move the pane content independently of divider drags. A field action keeps the same accessible name when its value changes.

## [DES-PANES] Size and focus

<!-- @see spec.md [FR-2] [NFR-1] -->

In [shell.rs](../../../crates/oxidevault-app/src/shell.rs), `fitted_widths` reduces the list toward 240 before reducing the sidebar toward 160. `fit_panes` uses the chosen widths for each resize. `remember_panes` records intentional divider changes through [preferences](../220-preferences/design.md). [pane_viewport](../../../crates/oxidevault-app/src/theme.rs) attaches a vertical scrollbar to each scroll handle. The shell takes focus if a child disappears so actions still have a target.

## [DES-DEC] Key Decisions

<!-- @see spec.md [FR-2] [FR-4] -->

The shell keeps requested pane sizes separate from the widths that fit the current window. It also separates applying a draft to the session from saving that session to disk. Selecting another entry and closing the vault require different decisions.

## [DES-EDIT] Detail and exit decisions

<!-- @see spec.md [FR-3] [FR-4] [NFR-1] -->

[Entry detail](../../../crates/oxidevault-app/src/entry_detail.rs) owns the [editor](../../../crates/oxidevault-app/src/entry_editor.rs). See the [entry design](../120-entries/design.md) for mutation rules. `expiry_badge` treats equality with the current time as expired. Field actions have names independent of their values. `browser_url` accepts HTTP and HTTPS, adds HTTPS to a bare address and rejects file and JavaScript links.

[Shell](../../../crates/oxidevault-app/src/shell.rs) routes the [dialog](../../../crates/oxidevault-app/src/dialogs.rs) response through `answer_switch_prompt` for entry changes or `answer_leave` for a session exit. Applying a draft calls the editor before selecting or leaving. An invalid draft stops the transition. `save_then_leave` in [session.rs](../../../crates/oxidevault-app/src/session.rs) carries the intended exit through the background save. Inactivity uses a separate [cover path](../230-session-safeguards/design.md).

## [DES-GEN] Standalone generation

<!-- @see spec.md [FR-5] -->

The [panel](../../../crates/oxidevault-app/src/generator_ui.rs) refuses to open over a prompt or covered session. `regenerate` invokes the [generator](../../../crates/oxidevault-app/src/generator.rs) described in the [generation design](../130-generation-and-totp/design.md) and keeps the result in a secret string. The panel's `reset` drops that value. Closing a panel does not shorten an existing clipboard deadline.

## [DES-DATA] Data Model

<!-- @see spec.md [FR-1] [FR-3] [FR-4] -->

`Session` holds the current tree, tags, list results, selected ID and detail. The editor owns pending field changes. A pending exit identifies the action to take on success, including the destination path for a vault switch.

## [DES-API] API Contracts

<!-- @see spec.md [FR-1] [FR-4] -->

`reload` issues `Command::List`, `Command::Tree` and `Command::Tags` and requests `Command::Entry` for a selection. `answer_leave` pairs a `LockChoice` with a `SessionEvent`. Cancel leaves the session in place. Discard still waits for a save already in progress.

## [DES-FILES] File Structure

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-5] -->

| Area | Files |
| --- | --- |
| Application exports and icons | [lib.rs](../../../crates/oxidevault-app/src/lib.rs), [icons.rs](../../../crates/oxidevault-app/src/icons.rs) |
| Startup and session | [main.rs](../../../crates/oxidevault-app/src/main.rs), [app.rs](../../../crates/oxidevault-app/src/app.rs), [session.rs](../../../crates/oxidevault-app/src/session.rs) |
| Panes and prompts | [shell.rs](../../../crates/oxidevault-app/src/shell.rs), [dialogs.rs](../../../crates/oxidevault-app/src/dialogs.rs) |
| Detail and standalone generation | [entry_detail.rs](../../../crates/oxidevault-app/src/entry_detail.rs), [generator_ui.rs](../../../crates/oxidevault-app/src/generator_ui.rs) |

## [DES-DEPS] Dependencies

<!-- @see spec.md [FR-1] [FR-2] [FR-4] -->

GPUI supplies the window, focus handles and input events. The [vault service](../100-vault-lifecycle/design.md) owns the unlocked vault and the [storage layer](../110-kdbx-storage/design.md) checks whether a save can replace the file.

## [DES-SEC] Security Considerations

<!-- @see spec.md [FR-3] [FR-5] [NFR-1] -->

A weak-password badge reports the warning without exposing the value. The standalone generator keeps its own result. Closing it drops that result while [session safeguards](../230-session-safeguards/design.md) continue to manage any clipboard copy.

## [DES-ERR] Error Handling

<!-- @see spec.md [FR-1] [FR-4] -->

A failed unlock leaves the unlock screen active. A validation error keeps the editor available for correction. A conflicting save cancels the exit so the user can recover the changes in another encrypted file.

## [DES-TEST] Testing Strategy

<!-- @see spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] -->

| Source | What to check |
| --- | --- |
| [desktop_help.rs](../../../crates/oxidevault-app/tests/desktop_help.rs) and [e2e_ui.rs](../../../crates/oxidevault-app/tests/e2e_ui.rs) | Help exits, invalid credentials keep the screen locked, and saved edits survive reopening. |
| [desktop_ui.rs](../../../crates/oxidevault-app/tests/desktop_ui.rs) | `a_smaller_window_keeps_the_detail_in_view_and_a_larger_one_restores_the_panes` distinguishes fitting from persistence. `lock_closes_the_generator_and_drops_its_value_and_the_copy` checks both copies. |
| [edit_ui.rs](../../../crates/oxidevault-app/tests/edit_ui.rs) | `quit_is_called_off_when_the_save_conflicts` covers a failed transition. |
| [Button names](../../../crates/oxidevault-app/src/dialogs/accessibility_tests.rs) and [theme.rs](../../../crates/oxidevault-app/src/theme.rs) | Check accessible names and contrast pairs for both palettes. These checks cannot establish what a native screen reader announces. |

## [DES-ROLLOUT] Migration / Rollout Plan

<!-- @see spec.md [FR-1] [FR-2] -->

Desktop 1.0.0 requests an initial window of 1120 × 720 and enforces a 960 × 720 minimum. Fitting an existing profile to that window requires no rewrite of the profile or vault. The 800 × 600 test viewport is a layout check only.
