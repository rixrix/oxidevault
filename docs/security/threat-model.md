# OxideVault threat model

A short, honest statement of what OxideVault protects, what it does not, and where its limits are. OxideVault has yet to undergo an independent security audit.

## What is protected

| Threat                                          | Protection                                                                                                                                                                                                                                                                                         |
| ----------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Someone gets a copy of the vault file           | The file is a standard KDBX vault: encrypted and authenticated with keys derived from your password and key file. Its strength is the strength of your credentials and of the key-derivation settings stored in the vault. OxideVault warns about weak settings.                                   |
| A damaged or tampered vault file                | The format's integrity checks reject it before any content is used. Tests flip bits and truncate files to confirm the result is an error, never a crash and never an opened vault. A file that declares an absurd key-derivation cost is refused before any work starts, so it can't hang the app. |
| A crash, full disk or power loss during a save  | The new file is written beside the vault, flushed, read back and verified, then swapped in atomically. The previous file is kept as a backup. A failed save leaves the original untouched.                                                                                                         |
| Data the app can't write back faithfully        | Before a vault is editable, OxideVault re-writes it in memory and compares. If anything would be lost, the vault opens read-only.                                                                                                                                                                  |
| Another app changed the vault while it was open | The save is refused rather than overwriting the newer file.                                                                                                                                                                                                                                        |
| A hostile import file (CSV, JSON, 1PUX)         | Size, item count, nesting depth and attachment limits; archives are read with declared sizes ignored; nothing is executed. An import is one undoable change that can be discarded.                                                                                                                 |
| A secret left on the clipboard                  | Copied values are cleared after 30 seconds if still on the clipboard, and on lock.                                                                                                                                                                                                                 |
| An unattended, unlocked app                     | The vault locks after a period without input; locking drops the decrypted data.                                                                                                                                                                                                                    |

## What is not protected

- **Malware or another person using your account while the vault is unlocked.** Anything that can read the app's memory, log keystrokes, capture the screen or read the clipboard can read your secrets. No password manager can prevent this.
- **A weak master password.** Key derivation slows guessing; it does not make a guessable password safe.
- **Clipboard history tools and universal clipboard.** A value copied to the clipboard may be recorded by other software before OxideVault clears it.
- **Backups, sync services and file-system snapshots.** Old copies of the vault stay encrypted with the credentials they had at the time. Changing the master password does not re-encrypt old copies.
- **Exports.** A CSV export is plain text by design. OxideVault says so before writing one.
- **The operating system.** Swap, hibernation images and crash dumps are outside the app's control today.

## Secrets in memory

While a vault is unlocked, its contents and the master credentials are in the app's memory. The credentials are needed to re-encrypt on save; they are never written to disk.

What is wiped when dropped: the master password and key-file bytes, passwords and protected fields handed to the interface, one-time-password secrets, attachment bytes in history views, import buffers, and the decrypted XML used by the preservation check.

Limits, stated plainly:

- The vault library holds the decrypted vault in ordinary memory while unlocked, and wipes protected values on drop only as far as it supports.
- Text typed into, or shown in, the interface passes through the UI toolkit's own buffers, which OxideVault can't wipe.
- Vault Health runs locally and reports counts and affected entries. OxideVault wipes the password copies it prepares for scoring. The strength estimator uses its own temporary buffers, which OxideVault cannot wipe.
- Wiping is best effort: the allocator or the compiler may have copied a value before it is wiped.
- Memory is not locked against swapping.

## Cryptography

OxideVault contains no cryptography of its own. Encryption, key derivation and integrity checks come from the `keepass` crate and the published Rust crates it uses. Vault contents are encrypted, never hashed. OxideVault does not change a vault's key derivation or format without telling you; the one automatic change, KDBX 4.0 saved as 4.1, is announced when the vault is opened.

## Trust

- **Vault library** (`keepass`, pinned): trusted for parsing and cryptography; its cryptographic paths have not yet been reviewed for this project (planned).
- **UI toolkit** (`gpui-pre`, `gpui-pre-platform`, `gpui-component`, pinned): chosen deliberately by the maintainer and treated as trusted.
- **Network**: OxideVault works offline. It has no online account or built-in cloud sync and collects no analytics or telemetry.

## Reporting a problem

Report suspected vulnerabilities privately to the repository maintainer, not in a public issue.
