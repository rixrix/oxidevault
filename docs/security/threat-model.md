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

For a terminal launch, **Allow once** releases the listed environment values in raw form to the paired client. The CLI builds a fresh child environment from the documented baseline and approved template keys. Each named environment has its own template and bindings. The child starts with a minimal environment: a fixed search path, the caller's `HOME`, `TMPDIR`, `TERM` and locale variables, and the template's keys. Child processes, their descendants and their output can expose an approved value. A changed executable or template invalidates the prepared request. Executable identity checks cannot freeze interpreters, dependencies or project source files. For a workflow lookup the desktop sends the token only to the configured GitHub API operation over HTTPS. The caller receives build metadata.

A browser fill releases the approved fields to the paired native host and extension for the selected HTTPS origin. Each step requires a new desktop approval. A single-use ticket binds the user name, the password or both to the chosen entry and connection. Page scripts can read filled fields and handle input events. On a page without a form, the desktop warns that scripts handle the login. There is no form destination to verify. The extension checks the requesting tab against the active tab and never submits the login. The extension checks the tab, document, form action and original controls before writing. The browser and extensions already able to inspect the page remain trusted. Chromium keeps its bearer in trusted extension storage. The Firefox build uses session storage and requires a new pairing after the browser exits. Each browser has its own native-host registration, and the desktop checks ownership before repair or removal.

The desktop records intent before delivery. A missing receipt leaves the outcome unknown. Locking, suspending and revoking invalidate outstanding authority, except for a grant marked to keep working, described below. A recipient can retain any value it already received.

For a linked Git worktree, the desktop can suggest bindings after you add the destination folder. It checks the common Git directory, reciprocal worktree records, relative project path, environment and template bytes. A process running as the same user can edit Git metadata and project files. These checks select a candidate. Only a separate confirmation copies the binding references. Review both locations and the code you plan to run. The desktop rechecks the match at confirmation, but a branch label cannot guarantee what code will run later. Each checkout needs its own command approvals.

`oxidevault-cli diagnose` and `describe` release no value and ask for no approval:

- A process that has not paired can learn from the desktop its protocol version and its build, and nothing about the vault. A paired terminal also learns whether the vault is unlocked and whether a folder it names is added, paused or unreadable. A folder that is not added and one that does not exist get the same answer.
- The build identifier detects an old or misplaced helper. It is not tamper protection: a replaced program can report any identifier. A development build made without the bundle script cannot be compared.
- When the system refuses access to the socket, the error does not say why. A coding tool's sandbox is one possible cause, and such a sandbox can also hide that the desktop is not running.
- `diagnose` checks the interpreter that a script's first line names. It reports a fault only for the forms it recognises, so a program without a reported fault can still fail to start.
- `describe` shows the comment on the line above a key. Anyone who can edit the project writes that text, and an agent that reads it should treat it as data. A commented-out assignment is not shown. A secret written as ordinary words in a comment is shown, and it can be read in the file as well.

**Who works through a pairing.** A terminal's pairing is for a person or for an agent. The client asks for one with `pair` or `pair --agent`, the pairing card shows it and the person confirms it. It can be changed on the Clients tab, which ends that client's timed approvals and cancels its waiting request. A pairing made before this existed counts as a person's and is shown as "use not set". The use is a statement about who works there. It does not identify the program that connects.

**Masking.** When an output stream of `run` is not a terminal, the CLI replaces each bound value in it with `[masked]`. For an agent's pairing it masks both streams and gives the command no controlling terminal. It is done by the CLI and reduces accidents. It is not a boundary:

- The approved command receives the real values. It can write them to a file, send them or transform them, and so can any program that it starts. The desktop learns the masking level from the client and cannot check it, so a changed client can state any level.
- A value is found as it is and in base64, base64 for URLs, hexadecimal, percent encoding and JSON escapes. For the last two the CLI knows what common encoders write, with the letters of an escape in either case, and the text with every byte or character escaped. A text that escapes another choice of characters passes. So does a value that is split, wrapped over lines, compressed or encoded in another way, and one inside a longer encoded text, such as an HTTP Basic header.
- Every released value is looked for, except one that equals the literal which the CLI itself read for that key in the template. Such a literal is in a project file already and is not masked.
- A timed approval records the level it was approved with and never covers a request that states less.
- After the command ends, the CLI looks at who can still write to its output, for standard output and standard error separately. When no process can write to a stream, the rest of it is written in full, however slowly it is read. When a process that the command left behind still can, the CLI waits for that stream for at most 2 seconds. The CLI stops forwarding new data from that stream and drops any unresolved masking prefix. An already submitted write may finish while the other stream drains. The other stream keeps its own output. The CLI warns about dropped output on standard error as a best effort: the warning may be left out when standard error is full or unavailable.
- The CLI starts a command in one of two ways when it masks. A detached command gets a session and a process group of its own: every command of an agent's pairing, and a person's command with `--mask`. An attached command stays in the caller's group: any other command of a person's pairing whose output is masked.
- When output cannot be written, the CLI tells the command to end and ends it by force 2 seconds later. For a detached command that reaches every process in the command's own group, also when the command itself has ended and left one there. A signal that ends the CLI during those 2 seconds does not cancel this: the group is ended at once, before the CLI ends. Only a kill signal to the CLI, which it cannot catch, leaves the group running. For an attached command the forced end reaches the command alone: a process that it started runs on and keeps its values. So does any process that left the group or started a session of its own.
- A detached command that ends by itself takes the rest of its own group with it. Every process there holds the released values, so the CLI tells the group to end when the command has exited, with any status, and ends it by force 2 seconds later, before the CLI ends. The 2 seconds do not depend on the output: they hold also while the CLI still waits for a slow reader to take the rest of it. That holds for a process that writes nothing and one that ignores the request, and a signal that ends the CLI in that time ends the group first. A background helper that the command meant to leave running is ended too. Not reached: a process that moved to a session or a group of its own, any process after a kill signal to the CLI, and everything that an attached command started.
- The CLI sends a signal to the command's process number, or to its group, only until it has collected the command's exit status. Until then the system gives that number to no other process. It sees the exit without collecting the status, and collects it last. After that it sends nothing, so a signal of the CLI cannot reach a process that was given the number later.
- A coding tool can consume Esc or Ctrl-C itself and leave a background task running with its values. Stop the task explicitly in the tool's background jobs and verify that it ended. If necessary, close the tool and check again.
- An interrupt or quit signal sent to the CLI is passed on to the command, except when the command is attached and the CLI runs in the foreground of a terminal. There a key press reaches both already. A signal sent to the CLI alone cannot be told from a key press, so in the foreground an attached command can miss an interrupt or quit that was sent to the CLI alone. Terminate and hang-up are always passed on, also when the command may have received them already. A kill signal cannot be passed on.
- An attached command is in the CLI's process group. A signal that is sent to that whole group, away from a terminal's foreground, can reach the command twice: once from the sender and once passed on by the CLI. Whether it does depends on timing, because two signals of one kind that arrive together count as one. macOS does not tell a process whether a signal was sent to it or to its group, so the CLI promises an attached command no exact count. A detached command is in a group of its own and gets each signal that the CLI passes on once.

**Request limits.** The desktop counts the requests of a paired terminal that can show a card or release a value: 30 in any 60 seconds for one client and 60 for all terminal clients together. Three denials in a row pause a client for five minutes. Six denials within ten minutes pause every terminal client. Those denials still count when that pause is over, so one more inside the same ten minutes pauses every client again. Three cards in a row that were shown and not answered pause their client until the wait ends or the person uses the window. A pause also stops a timed approval from being served, and **Resume** on the Clients tab lifts it. The limits live in memory and outlast a lock, and quitting the app resets them. One pairing holds at most 4 of the 16 connections. A process that never pairs can still take the others, which denies service and releases nothing. The limits slow a client that asks too often. They do not tell a careless agent from a hostile one.

**The agent pack.** `oxidevault-cli agent show` prints a skill and an instructions snippet that are part of the program, and writes no file. The rules in them are advisory: an agent can ignore them, and the desktop enforces none of them except the approval, its scope and the request limits.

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

## Offline hook input

`oxidevault-cli scan --hook claude-code` and `oxidevault-cli scan --hook codex` accept one UTF-8 JSON object of up to 1 MiB. Both expect `PreToolUse`, tool name `Bash` and a string at `tool_input.command`. Metadata such as paths, descriptions and identifiers has no authority. The classifier applies the same 65,536-byte command limit as `scan --command`. Missing or duplicate required fields, unsupported commands and findings all produce the same refusal on stderr and exit 2. A clean check exits 0 silently.

This is a check of the supplied input only. No host configuration is installed and no execution permission is granted. A host can skip the hook, continue on timeout or retain a proposed command even if execution is refused. Keep credentials out of prompts and command lines. Rotate a credential exposed in an input, even after refusal.

## Offline command check

`oxidevault-cli scan --command` accepts one UTF-8 line of up to 65,536 bytes including any final newline. It checks the text locally without expanding or executing it, writing files, pairing or contacting the desktop or network. Reports use fixed descriptions and count arguments from 1, including the program. They omit the input. A shell or coding tool may already have recorded it.

The check recognises some literal credentials and direct calls to the Git credential helper. Unrecognised secrets can pass. A clean result grants no approval. Treat malformed, unsupported or oversized input as unchecked and review it before proceeding.

## Local file scan

Plain `scan` checks the current directory tree, including hidden and ignored working files, and separately reads staged changes under that directory from Git. Use it only in the project you intend to review. The optional `--home` adds a fixed list of settings and instructions. No vault, desktop or pairing is involved. Git reads raw staged objects with optional locks, replacement objects, external diffs, text conversion and lazy fetch disabled.

Findings contain a source, relative location, line and category. Treat the report as private. Filenames can be sensitive even after escaping and pattern-based redaction. Skipped files and unsupported ignore syntax are coverage gaps. A clean scan cannot rule out a leak. The working directory and index can change between checks. Run on a stable checkout you trust, review pending changes yourself and rotate any exposed credentials.

## Exact project comparison

`scan --exact` asks the unlocked desktop to compare the current contents of selected working files against the selected template’s run bindings. Treat the requesting terminal and the project tree as untrusted. Check the client, folder, environment and counts before allowing a single comparison. A timed run approval cannot authorise this request. Deny unexpected scans.

The terminal submits sorted relative paths. One request covers at most 512 paths, 32 KiB for the JSON path array and 16 MiB of file data. The desktop checks the project and template again, opens relative to directory handles without following links, and skips non-regular files and files with multiple hard links. Contents can change during the scan. Use a stable checkout. A size failure discards the report.

Only the desktop compares values. It limits their combined size to 64 KiB, excludes values shorter than 20 bytes and checks literal bytes and supported encodings. A completed report retains at most 256 path, line and alias rows. Treat these labels as private. Copying places the report on the system clipboard, where other apps or clipboard managers can retain it even after clearing.

The receipt states coverage, including skipped request paths with fixed reasons and whether short values were excluded. Neither the receipt nor Activity states whether anything matched. The reader continues after a match or a full report. Runtime can vary with the data and system load. No constant-time guarantee is made. Inspect skipped files and exclusions separately. An empty report cannot rule out leaks in other files, shorter values or unsupported encodings.
