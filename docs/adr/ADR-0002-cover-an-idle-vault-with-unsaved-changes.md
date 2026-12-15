---
afx: true
type: "ADR"
status: "Accepted"
owner: "@rixrix"
version: "1.1"
created_at: "2026-12-14T07:30:00.000Z"
updated_at: "2026-12-14T11:30:00.000Z"
tags: ["adr", "idle-lock", "vault-editing"]
---

# ADR-0002 — Cover an idle vault with unsaved changes

This record supersedes [ADR-0001](ADR-0001-idle-lock-with-unsaved-edits.md). The maintainer decided it on 14 December 2026.

## Context

ADR-0001 kept an idle vault unlocked while it had unsaved changes. The only sign was a warning in the footer. In a test run a forgotten draft held a vault open and readable for almost seven hours.

The idle timer also stood still while the machine slept. A vault left open when the machine went to sleep was still open after the wake.

## Decision

When the idle time passes and there are unsaved changes, cover the window. Unsaved changes are an entry editor with changes, changes in the open vault that are not in the file yet, or a save that is still running.

- The cover replaces everything in the window. It shows no vault content and lets no menu item, shortcut or file picker reach the vault.
- The cover asks for the master password, and the key file if there is one. The right answer returns to the same draft, selection and dialog.
- If the vault has a password, the cover offers the key file that is remembered for it, as the unlock screen does. If the key file alone opens the vault, the cover offers none, because anyone could then unlock it. It does not show whether the master key was changed.
- The answer does not stay in the fields. It is removed when it is submitted, and 30 seconds after the last input.
- The answer is compared with the credentials of the open vault, not with the file. After a master-key change that is not saved yet, the new credentials are the right answer.
- A wrong answer does not say which part was wrong. Each one adds a wait of 1, 2, 4, 8, 16 and then 30 seconds.
- The vault file is neither read nor written by the cover. A save that was already running finishes. If nothing is left to save after it, the vault locks.
- A vault without unsaved changes locks at the idle time, as before.
- Idle time includes time asleep on macOS. If the clock cannot be read, the vault counts as idle.
- Every key, click and text from an input method counts as use. A key that is held down counts once, and values that the app fills in do not count.
- A file picker that was open before can still answer under the cover. Its answer is dropped.

Quit and the close button work under the cover, but cannot save. The cover offers to unlock first, or to discard the changes and quit. Discarding needs a second confirmation. The person can also discard and quit while an answer is being checked, because a key file on a slow disk can hold the check up. **Lock** does nothing under the cover, because the content is already hidden and locking would lose the changes.

Local access behaves as it does at any idle time. Every timed approval that is not marked to keep working ends, also when a save had suspended local access before. A marked one is still served. The cover says how many there are and offers **Stop all**, which needs no password, as on the lock screen. After a save had suspended local access, marked approvals are refused too and the cover does not mention them. Every other request is refused until the person unlocks and resumes local access.

Clipboard clearing keeps its own timer.

## Rationale

The reason for ADR-0001 still holds: an unfinished password may already be in use on another service, so losing it or saving it without asking can do harm. The cover keeps that promise and ends the time without a limit in which anyone at the machine can read the vault.

Comparing with the open vault keeps the person's way back to the draft independent of the file. Another program can change or remove the file without locking the person out.

## Consequences

The decrypted vault, the draft and the master credentials stay in the app's memory while the window is covered. The cover protects against a person at the screen and keyboard. It does not protect against software that can read the app's memory. Only a lock removes the vault from memory.

A person at the keyboard without the password can discard the changes and quit. They could also end the app or switch the machine off, so the cover does not try to prevent it. The vault file stays as it was last saved.

The app cannot close a file panel of the operating system. A panel that was open at the idle time stays on the screen next to the cover, or next to the unlock screen. It can show a file name that the app suggested, such as the name of an attachment. Nothing can be saved or loaded through it.

Quit in the Dock menu, logout and shutdown end the app without the question about unsaved changes, with or without the cover. The UI toolkit offers no way to hold them back. The unsaved changes are lost then, and the vault file stays as it was last saved.

The answer is checked without the vault's slow key derivation. The growing wait limits guessing at the keyboard.

Outside macOS the app has no clock that counts sleep without a new dependency. There the idle time is measured as before. On Linux it does not include sleep.

## Alternatives Considered

- **Lock and keep an encrypted draft on disk.** This would remove the vault from memory. It adds a new secret file with its own recovery cases, and a draft can conflict with a vault file that another program changed.
- **Save or discard automatically, then lock.** Saving can publish an edit the person meant to cancel. Discarding can lose the only copy of a credential.
- **Keep ADR-0001 and make the warning stronger.** The vault would still be readable without a limit while nobody is there.
