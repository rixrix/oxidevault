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
| A secret left on the clipboard | The app attempts to clear its copied value after the interval selected at copy time (default 30 seconds) on lock, or when you choose **Clear now**. It leaves clipboard contents alone if they differ from the copy. Other software may already have copied it. |
| An unattended, unlocked app | A vault without unsaved changes locks after the configured idle interval (default five minutes). With unsaved changes the window is covered instead: no vault content is drawn and no command reaches the vault until the master password, and the key file if there is one, is given again. On macOS the interval includes time asleep. **The decrypted vault, the draft and the master credentials stay in memory while the window is covered.** After a lock, copies may remain in memory. |

Copy notices are shown only inside the app. They can show the field name and entry title, and are removed when the vault is locked or covered. They never include the copied field value.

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
- A covered window hides the vault from a person at the machine, not from software that can read the app's memory. The vault stays decrypted in memory for as long as the cover is up, which has no limit. The master password typed on the cover is compared in constant time with the one the app already holds, without the vault's slow key derivation. Wrong answers add a wait of up to 30 seconds.
- Text in the password field of the cover is removed when it is submitted and 30 seconds after the last input. The cover names the remembered key file only if the vault also has a password.
- The app cannot close a file panel of the operating system. One that was open at the idle time stays visible beside the cover or the unlock screen, and can show the name of an attachment. What is chosen in it is dropped.
- A key file must be a regular file of at most 64 MB. OxideVault refuses pipes, devices and larger files before reading them.
- Quit in the Dock menu, logout and shutdown end the app without asking about unsaved changes, because the UI toolkit offers no way to hold them back. The changes are lost and the vault file stays as it was last saved.
- A person at a covered window can discard the unsaved changes and quit without the password, after a second confirmation. They cannot save.

## Cryptography

The `keepass` crate and its dependencies handle KDBX encryption, key derivation and integrity checks. Saving a KDBX 4.0 file writes version 4.1. The app displays this conversion when opening the vault.

## Trust

- **Vault library** (`keepass`, pinned): trusted for parsing and cryptography; its cryptographic paths have not yet been reviewed for this project.
- **UI toolkit** (`gpui-pre`, `gpui-pre-platform`, `gpui-component`, pinned): chosen deliberately by the maintainer and treated as trusted.
- **Network**: OxideVault works offline. It has no online account or built-in cloud sync and collects no analytics or telemetry.

## Paired local clients on macOS

Local access starts disabled. An unlocked desktop checks the Unix peer credentials and a separately enrolled terminal or browser bearer. The operating-system account controls these files. A pair identifies its enrollment. Other software controlling that account can impersonate an enrolled client or tamper with user-owned executables.

Terminal pairing compares codes on the controlling terminal. A terminal may pair under a label set in `OXIDEVAULT_CLIENT`; each label keeps its own token file in the local access folder, so sessions do not share a bearer, and the label is a self-declared name that proves nothing. The local protocol is at version 4. Besides `run` and the status lookups, a paired terminal may ask for `list_projects`, which returns project paths, environment names, alias names and states for the open vault and never a value. A paired terminal may ask the desktop to add a project. The desktop shows the folder and template name before opening a new project. A folder confirmation occupies the same queue and client slot as a release request. The binding picker checks that the chosen directory still has the same identity when the user saves.

For a terminal launch, **Allow once** releases the listed environment values to that terminal. The CLI builds a fresh child environment from the documented baseline and approved template keys. Each named environment has its own template and bindings. The child starts with a minimal environment: a fixed search path, the caller's `HOME`, `TMPDIR`, `TERM` and locale variables, and the template's keys. Child processes, their descendants and their output can expose an approved value. A changed executable or template invalidates the prepared request. Executable identity checks cannot freeze interpreters, dependencies or project source files. For a workflow lookup the desktop sends the token only to the configured GitHub API operation over HTTPS. The caller receives build metadata.

A browser fill releases the approved fields to the paired native host and extension for the selected HTTPS origin. Each step requires a new desktop approval. A single-use ticket binds the user name, the password or both to the chosen entry and connection. Page scripts can read filled fields and handle input events. On a page without a form, the desktop warns that scripts handle the login. There is no form destination to verify. The extension checks the requesting tab against the active tab and never submits the login. The extension checks the tab, document, form action and original controls before writing. The browser and extensions already able to inspect the page remain trusted. Chromium keeps its bearer in trusted extension storage. The Firefox build uses session storage and requires a new pairing after the browser exits. Each browser has its own native-host registration, and the desktop checks ownership before repair or removal.

The desktop records intent before delivery. A missing receipt leaves the outcome unknown. Locking, suspending and revoking invalidate outstanding authority, except for a grant marked to keep working, described below. A recipient can retain any value it already received.

## Timed approvals (grants)

A coding tool can repeat one command many times a minute. **Allow for…** on a run request approves that exact command for a chosen time, so the person is not asked for each repeat. Each use still runs the whole release path: the plan is rechecked, the intent is recorded before release and the pair's single waiting slot applies. Only the prompt is skipped. Every use writes a history record that names the grant.

**What a grant covers.** Exactly the approved plan: the pair, the project folder, the environment, the template digest, the resolved program with its recorded identity, the argument list in order, and the set of bindings. A request matches only if every part is equal. A different argument, a changed template or a replaced program asks again.

**What it never covers.** Pairing, adding a project, a browser fill and a workflow lookup always ask. A longer lifetime never widens what a grant matches. A grant offers no way to name, list or extend one: no client receives its identifier.

**Limits.** The person chooses 15 minutes, 30 minutes, 1 hour, 4 hours or a custom time from 5 minutes to 12 hours, counted from approval and not extended by use. A grant allows 100 uses for each 15 minutes of lifetime, so 100 to 4,800. Eight may be active; a ninth offer shows **Allow once** only. Grants live in the desktop's memory and are never written to the journal or any file, so none survives a restart. The desktop never restores one.

**What ends one.** The first of: its lifetime; its use count; **Stop** on its row or **Stop all**; the vault lock, or idle suspension, unless it is marked to keep working; **Pause** or **Pause project**; turning local access off; opening another vault; quitting; revoking its pair; removing its project; a change to a template, program or binding it covers; any change to an entry it covers, recorded as `entry_changed`; and a failed history write, which also refuses that use. Each end is immediate and recorded with its reason. An internal pause during save or upgrade ends none, and each grant is compared again afterwards. The idle time ends an unmarked grant during such a pause too.

**What counts as a change to a covered entry.** The desktop keeps a salted digest of every entry a grant's bindings read, whether or not the binding reads the field that changed. Moving the entry or a group above it, recycling, deleting or expiring it, and editing any field, tag or attachment of it each change the digest and end the grant. The digest is compared when the vault changes, every two seconds and before each use. Renaming a group above the entry does not end a grant, and neither does a change to the entry's earlier versions, its last access time or its usage count. While the vault is locked nothing can be compared, so a kept approval is compared when the vault is next opened, before anything is released from it.

**A grant that outlasts the lock.** The person opts in at approval with **Keep working after the vault locks**, and the card names the keys that stay available. At approval the desktop copies the values of that grant's bindings, and nothing else, into a holder that is separate from the vault session. The holder uses the same wiping container as the vault's own values and is never written to disk. The vault still locks as usual: its keys and every value outside the holders are wiped, and no setting defers a lock. The holder lives until the grant ends, at most 12 hours, and is wiped at that moment. Time asleep counts toward the lifetime. A held value is not refreshed, because an entry cannot change while the vault is locked. After an unlock every held value is compared with the vault at once and before any request is answered, so a field that changed ends its grant even if local access has not been turned on again.

**While locked.** The endpoint stays open only while a holder exists. A request that matches a held grant runs against the holder. Every other request, including one from the same client, is answered `locked`. Pairing, binding, adding a project and browser fills wait for an unlock. The lock screen shows how many timed approvals still work, with no command, path or key name, and offers **Stop all**. Stopping reduces access, so it needs no password. At the next unlock the desktop reports what ran under held grants: the command, the count, the first and last times and how each ended.

**What a same-user process can and cannot do.** While a grant lives, a process that can use the paired client's bearer can run the approved command again, up to the use limit, and the values in the holder sit in desktop memory with nobody watching. It cannot change the command, the arguments, the project or the keys, reach any other entry, or create, extend or mark a grant. Output of an approved command can expose its values to whatever reads it.

**Terminal visibility.** A process with a terminal pair credential can read that pairing’s overview while the vault is unlocked and visible. Timed approvals disclose project, environment, remaining lifetime and uses. Activity reports kind, outcome, time and scope. Neither includes commands, arguments or grant identifiers. A pending launch includes the program and arguments submitted by this pairing. The watch screen omits arguments, but another process with the same credential can read them over the protocol. A process that can read a pending command learns what to replay once a timed approval for it exists. Keep secrets out of command arguments. Separate labels do not isolate mutually untrusted processes under one operating system account.

The overview has a separate refresh limit per pair. Polling neither consumes a grant nor resets the desktop idle timer. Lock and cover refuse the request without rows. The view replaces rows on error and expires an unanswered sample after two seconds. A terminal recorder may retain content already displayed.

**Known limits.**

- Grant lifetimes are measured on the system's raw monotonic clock, which the platform documents as counting time asleep and as unaffected by changes to the wall clock. The wall clock only displays the end time. A failed clock read ends the approvals it was asked about, recorded with the lifetime reason, and no approval is made without a reading. A reading earlier than the last one counts as a failed read.
- That the raw monotonic clock counts sleep was observed on macOS 26.6.1 on Apple silicon: a five-minute approval whose end passed during system sleep was recorded as ended with `lifetime` at the next wake, and its command asked again.
- On macOS the vault's idle timer uses the same clock and counts time asleep. The app checks it when the system reports the wake, when the window comes to the front, before each key, click and menu action, before each drawn frame and once a second. The screen can show the last frame from before the sleep until the first of these checks runs, normally within a second. A failed clock read counts as idle. These checks are covered by tests with a substituted clock. An attended sleep has not been recorded yet. Observed on macOS 26.6.1 on Apple silicon: after a sleep past the idle time, a vault with an unsaved entry was covered and a vault without changes was locked.
- On other platforms the idle timer does not use a clock that is known to count sleep. On Linux, a vault left open when the machine sleeps is still open when it wakes, and locks or is covered after the rest of the idle interval.
- While an idle window is covered, a timed approval marked to keep working is still served, as at any idle time. **Stop all** on the cover ends it without the master password, as on the lock screen. Stopping a single approval needs the master password first, because the local access screen is hidden too. If a save suspended local access before, marked approvals are refused until **Resume** and the cover does not mention them.
- A grant ends when an entry it covers changes in any way, or when the comparison cannot be made, as described above.
- A grant covers the command, not what the command reads. A program such as a build tool, test runner or script interpreter takes its behaviour from files in the project and from the person's own configuration. A process that can edit those files can change what an approved command does with its values and run it again without a prompt, up to the use limit. Approve for a time only a command whose inputs you would trust for that time, and prefer a program that does one fixed thing.
- The child's `HOME` comes from the account database and never from the caller, the temporary folder is passed on only when it is a private folder of the same user, and terminal and locale values only when they are plain names. The files in that home folder are still the person's own and can be changed by any process running as them.
- A connection receives one release under a grant at a time: the next is answered `busy` until the last is acknowledged. Uses of grants keep at most 200 history records of their own, so a busy grant does not push pairings, approvals and changes out of history.
- An operating-system logout is recorded as a quit. The desktop does not observe a separate logout signal. Instead, while local access is on, it compares the owner of the console device with the app's user every two seconds, before it serves anything. When another user owns the console, or the owner cannot be read, every approval ends with the reason `logout`, local access turns off and the desktop window says so. Only **Turn on** in the desktop window opens it again, also after the person switches back.
- Detection of a user switch can take up to the two-second recheck, and a request made in that time can still be served. The check compares the console device's owner with the app's user, so at the login window, or in a session whose console belongs to another account, local access turns off. It was observed on macOS 26.6.1 on Apple silicon by a switch to the login window and back: the approved command was refused during the switch and after it. A locked screen alone does not change the owner and ends nothing. A switch into a second account's desktop was not observed.
- The local access journal is forward-only. A build older than this one refuses a journal that holds a record it does not know, such as an approval ended with `entry_changed`. Local access then cannot be turned on in the older build until the journal is removed and clients are paired again. Nothing is released in that state, and vault files are not touched.
- Pause state is kept in memory only. Quitting or locking clears it.

## Reporting a problem

Use the [security policy](../../SECURITY.md) to report suspected vulnerabilities privately.
