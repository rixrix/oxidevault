# OxideVault threat model

OxideVault has yet to undergo an independent security audit. The controls below describe application behavior and known limits.

## What is protected

| Threat | Protection |
| --- | --- |
| Someone gets a copy of the vault file | The file is a standard KDBX vault: encrypted and authenticated with keys derived from your password and key file. Its strength is the strength of your credentials and of the key-derivation settings stored in the vault. OxideVault warns about weak settings. |
| A damaged or tampered vault file | Tamper tests cover selected bit flips and truncations. They check that opening fails without a panic. OxideVault checks key-derivation cost limits before deriving the key. |
| A crash, full disk or power loss during a save | The new file is written beside the vault, flushed, read back and verified, then swapped in atomically. With backups enabled, the previous encrypted file is backed up before replacement. Failures before replacement leave the original intact. On Unix, a directory sync failure can report an error after replacement. Windows crash durability is unverified. |
| Data the app can't write back faithfully | Before a vault is editable, OxideVault re-writes it in memory and compares. A detected mismatch makes the vault read-only. Coverage depends on the fields the check compares. |
| Another app changed the vault while it was open | The app checks for external changes before saving and refuses a detected conflict. The user can save local edits to a new, verified encrypted KDBX with the session’s current credentials. Recovery preserves the source file and its backup. A concurrent write after the ordinary save check can still race with replacement. |
| A hostile import file (CSV, JSON, 1PUX) | Importers apply limits such as size, item count and nesting depth. Archive processing checks the bytes read. An import can be discarded before saving. |
| A secret left on the clipboard | The app attempts to clear its copied value after the interval selected at copy time (default 30 seconds) and on lock. Other software may already have copied it. |
| An unattended, unlocked app | A clean vault locks after the configured idle interval (default five minutes). Unsaved editor or vault changes defer the lock and trigger a footer warning. Copies may remain in memory. |

## What is not protected

- **Malware or another person using your account while the vault is unlocked.** Anything that can read the app's memory, log keystrokes, capture the screen or read the clipboard can read your secrets. No password manager can prevent this.
- **A weak master password.** Key derivation slows guessing; it does not make a guessable password safe.
- **Clipboard history tools and universal clipboard.** A value copied to the clipboard may be recorded by other software before OxideVault clears it.
- **Backups, sync services and file-system snapshots.** Old copies of the vault stay encrypted with the credentials they had at the time. Changing the master password does not re-encrypt old copies.
- **Exports.** A CSV export is plain text by design. OxideVault says so before writing one.
- **The operating system.** Swap, hibernation images and crash dumps are outside the app's control today.

## Secrets in memory

While a vault is unlocked, its contents and the master credentials are in the app's memory. The app retains credentials for saving. Operating system copies are outside its control.

The app uses best-effort wiping for the master password and key-file bytes, passwords and protected fields handed to the interface, one-time-password secrets, attachment bytes in history views, import buffers, and the decrypted XML used by the preservation check.

- The vault library holds the decrypted vault in ordinary memory while unlocked, and wipes protected values on drop only as far as it supports.
- Text typed into, or shown in, the interface passes through the UI toolkit's own buffers, which OxideVault can't wipe.
- Vault Health runs locally and reports counts and affected entries. OxideVault wipes the password copies it prepares for scoring. The strength estimator uses its own temporary buffers, which OxideVault cannot wipe.
- The allocator or the compiler may have copied a value before it is wiped.
- Memory is not locked against swapping.

## Cryptography

The `keepass` crate and its dependencies handle KDBX encryption, key derivation and integrity checks. Saving a KDBX 4.0 file writes version 4.1. The app displays this conversion when opening the vault.

## Trust

- **Vault library** (`keepass`, pinned): trusted for parsing and cryptography; its cryptographic paths have not yet been reviewed for this project.
- **UI toolkit** (`gpui-pre`, `gpui-pre-platform`, `gpui-component`, pinned): chosen deliberately by the maintainer and treated as trusted.
- **Network**: OxideVault works offline. It has no online account or built-in cloud sync and collects no analytics or telemetry.

## Paired local clients on macOS

Local access starts disabled. An unlocked desktop checks the Unix peer credentials and a separately enrolled terminal or browser bearer. The operating-system account controls these files. A pair identifies its enrollment. Other software controlling that account can impersonate an enrolled client or tamper with user-owned executables.

Terminal pairing compares codes on the controlling terminal. A paired terminal may ask the desktop to add a project. The desktop shows the folder and template name before opening a new project. A folder confirmation occupies the same queue and client slot as a release request. The binding picker checks that the chosen directory still has the same identity when the user saves.

For a terminal launch, **Allow once** releases the listed environment values to that terminal. The CLI builds a fresh child environment from the documented baseline and approved template keys. Each named environment has its own template and bindings. Child processes, their descendants and their output can expose an approved value. A changed executable or template invalidates the prepared request. Executable identity checks cannot freeze interpreters, dependencies or project source files. For a workflow lookup the desktop sends the token only to the configured GitHub API operation over HTTPS. The caller receives build metadata.

A browser fill releases username and password to the paired native host and extension for the selected HTTPS origin. Page scripts can read both fields and handle input events. The extension checks the tab, document, form action and original controls before writing. The browser and extensions already able to inspect the page remain trusted. Chromium keeps its bearer in trusted extension storage. The Firefox build uses session storage and requires a new pairing after the browser exits. Each browser has its own native-host registration, and the desktop checks ownership before repair or removal.

The desktop records intent before delivery. A missing receipt leaves the outcome unknown. Locking, suspending and revoking invalidate outstanding authority. A recipient can retain any value it already received.

## Reporting a problem

Use the [security policy](../../SECURITY.md) to report suspected vulnerabilities privately.
