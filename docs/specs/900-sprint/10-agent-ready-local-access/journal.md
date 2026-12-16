---
afx: true
type: JOURNAL
owner: "@rixrix"
created_at: "2026-12-12T13:19:37.000Z"
updated_at: "2026-12-16T08:37:00.000Z"
tags: ["10-agent-ready-local-access", "journal"]
---

# Sprint 10 planning journal

<!-- prefix: ARL -->

> Quick captures and discussion history for AI-assisted development sessions.

## Captures

<!-- Quick notes during active chat - cleared when recorded -->

---

## Discussions

<!-- Recorded discussions with IDs: ARL-D001, ARL-D002, etc. -->
<!-- Chronological order: oldest first, newest last -->

### ARL-D001 - Sprint scaffold and scope

`status:active` `2026-12-12T13:19:37.000Z` `[scope, scaffold]`

**Context**: Sprint 09 is pushed to its pull request and waiting on CI. The maintainer asked for a Sprint 10 draft, compliant with the sprint format.

**Summary**: The brief was scaffolded from the sprint template with all three sections drafted. Scope is four groups: Sprint 09 debt, agent ergonomics, leak reduction and a Git credential helper. Nothing is approved and nothing is built.

**Progress**:

- [x] Brief scaffolded with Spec, Design and Tasks drafted
- [x] Structural verify run against the format's seven checks
- [ ] Spec approval
- [ ] Design approval
- [ ] Tasks approval

**Decisions**:

- Timed approval and one vault for many projects are left out of scope because Sprint 09 built them. `status --all` and `projects` already exist, so only `describe` and `doctor` are new commands for agents.
- Six open questions carry proposed defaults and none is marked blocking. Question 1 (the clock, and the `time` feature of `nix`) and question 2 (redaction reverses a Sprint 09 non-goal) are the maintainer's to confirm at Spec approval.
- The agent pack is shipped as files and printed by the CLI. The CLI writes nothing into another tool's configuration.

**Notes**:

- **[ARL-D001.N1]** **[2026-12-12T13:19:37.000Z]** Code paths in the brief were checked against the Sprint 09 branch file listing. New files (`limiter.rs`, `doctor.rs`, `describe.rs`, `agent.rs`, `git.rs`, `redact.rs`, `integrations/agents/`) do not exist yet. The four technical questions in the Design are unverified and belong to Phase 0. `[evidence]`

**Related Files**: 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D002 - Version 2.0: interface overhaul joins the sprint

`status:active` `2026-12-13T11:05:44.000Z` `[scope, interface, security, dependencies]`

**Context**: Sprint 09 merged to `main` as pull request 6 on 2026-12-13. The maintainer asked for the next sprint to carry a large improvement to the desktop and extension interfaces, a better CLI with a full-screen view built on a flexible Rust crate, and a fresh web review of what agent-based coding needs for credential security. Offered a split across two sprints, the maintainer chose one: "all of these in the sprint 10, but split into phases, interface overhaul and the main meat".

**Summary**: The brief was rewritten as version 2.0 in three parts. A debt gate (Phases 0 and 1) closes the Sprint 09 items and freezes protocol version 4. Part A (Phases 2 to 4) is the interface overhaul for desktop, extension and CLI. Part B (Phases 5 to 7) is agent readiness, leak reduction and the Git helper. Phase 8 closes. Nothing is approved and nothing is built. The version 1.0 text was untracked, so a copy was kept outside the repository before the rewrite.

**Progress**:

- [x] Main branch changes recapped and the earlier plans reviewed
- [x] Web research recorded in two notes
- [x] Brief rewritten as version 2.0 with Spec, Design and Tasks drafted
- [x] Structural verify and Markdown lint run
- [ ] Spec approval
- [ ] Design approval
- [ ] Tasks approval

**Decisions**:

- Part A runs before Part B. `doctor`, `describe`, `guard`, `scan` and the Git card are new output and a new card, and each is built once on the new renderer and card layout. The debt is on `main` and goes first.
- Requirement identifiers `[FR-1]` to `[FR-11]` and `[NFR-1]` to `[NFR-5]` keep their numbers. New ones are `[FR-12]` to `[FR-31]`, `[NFR-6]` and `[NFR-7]`. Task groups were renumbered on purpose, because nothing referred to them yet: old 2.x is now 5.x, old 3.x is 6.1 and 6.2, old 4.x is 7.x and old 5.x is 8.1 and 8.2.
- `[NFR-5]` changed from "no new crate" to an approved list with exact pins. The full-screen view is a separate program so the binary that performs `run` gains no terminal-interface crate.
- The client rate-limit code is named `client_limited`. `rate_limited` already exists in protocol version 3 for the workflow provider.
- The inline-credential check is local patterns and never asks the desktop. An exact comparison with vault values would let a paired client test guesses without an approval. The exact tier of `scan` therefore always asks, and the desktop reads the files itself.
- The extension gets a shortcut, a context menu and three login shapes, and still injects nothing into a page. A page step receives only the fields it shows.
- The full-screen view is read-only. A terminal that could approve its own request would remove the reason for the desktop card.
- Open Question 5 is resolved by the maintainer's choice above. Questions 7 to 14 are new and carry proposed defaults.

**Notes**:

- **[ARL-D002.N1]** **[2026-12-13T11:05:44.000Z]** Checked against the merged tree by the drafting session: the component list of the pinned interface library in the local registry, the crates already in `Cargo.lock`, the protocol's operations and codes, the extension's manifest permissions and form rule, and the gate on the **Local access** menu item. `[evidence]`
- **[ARL-D002.N2]** **[2026-12-13T11:05:44.000Z]** Not checked by the drafting session: the web sources in the two research notes, the crate counts, and whether each component behaves as needed at the pinned version. Phase 0 covers the last two. New file paths in `[DES-FILES]` do not exist yet. `[limits]`
- **[ARL-D002.N3]** **[2026-12-13T11:05:44.000Z]** Three written rules conflict with the new scope and need the maintainer's word at gate G0: the interface principle "No custom visual design" in the blueprint (Open Question 8), the issue 7 line "no new interface dependency", and the earlier "no new crate" rule (Open Question 7). `[decision-needed]`

**Related Files**: 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D003 - Publication check, approval and tracking issue

`status:active` `2026-12-13T11:12:16.000Z` `[approval, publication]`

**Context**: The maintainer asked for a check that the brief and this journal leak no private data and name no competitor, approval if they are clean, and a GitHub issue with high-level information only.

**Summary**: The check found no competitor or vendor name, no personal data, no local path and no secret-shaped string. It found references that did not belong in a publishable brief, and they were removed. After the fixes both files were scanned again and are clean. Spec, Design and Tasks are approved at version 2.0, and issue 9 tracks the sprint.

**Progress**:

- [x] Brief and journal scanned, fixed and scanned again
- [x] Spec approved
- [x] Design approved
- [x] Tasks approved
- [x] Tracking issue filed and linked from the brief

**Decisions**:

- Links from the brief to research notes were replaced with one sentence. The conclusions that matter are in `[DES-DEC]`, `[DES-DEPS]` and `[DES-SEC]`.
- Two claims that had no citation in the brief were reworded as plain statements of risk.
- The debt items in the Problem Statement were checked against `docs/security/threat-model.md` on `main`, which already lists the clock, entry-move and logout limits. The brief discloses nothing new about them.
- Approval does not settle Open Questions 1 and 7 to 14. They keep their proposed defaults until gate G0, which now names the crate approval in `[NFR-5]`.

**Notes**:

- **[ARL-D003.N1]** **[2026-12-13T11:12:16.000Z]** Scan terms: names of other credential and secret tools, coding tools and security vendors; home and temporary paths; names and email addresses; links that leave the sprint folder; token-shaped strings. Remaining matches are the synthetic address from the demo vault in a sketch and the words "public repository" in a user story. `[evidence]`
- **[ARL-D003.N2]** **[2026-12-13T11:12:16.000Z]** Approval audits: 31 functional and 7 non-functional requirements, each with an acceptance criterion; no open question marked blocking; 19 design sections with the decisions table filled; 44 task groups, each with a files comment, an `@see` comment and at least one criterion; every anchor referenced. Markdown lint and format check pass. `[evidence]`
- **[ARL-D003.N3]** **[2026-12-13T11:12:16.000Z]** The issue text was scanned with the same terms before filing. It names no crate, no research source and no file outside the public tree. `[evidence]`

**Related Files**: 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D004 - Task 0.5: what the new requests tell a paired client

`status:active` `2026-12-13T11:21:46.000Z` `[phase-0, security, analysis]`

**Context**: Task 0.5 asks what a paired client learns from `client_overview`, `scan_exact` and `worktree_offer` that it could not learn before, and what bounds each. The baseline is protocol version 3 as merged and the published threat model. The attacker considered is a process of the same OS user that can use a paired client's bearer, and a coding agent that controls the files in its project folder. This is an analysis of the design. No code was run for it.

**Summary**: The worktree offer adds nothing a client could not already learn. The overview and the exact scan each add something that the design did not bound. Both have a proposed change for gate G0.

#### Baseline: what a paired client can learn today

- Every project folder and environment in the open vault, each key and alias, and whether each alias is bound (`list_projects`, `check_bindings`).
- The vault and access state, from the codes `locked`, `suspended` and `disabled`.
- The outcome of its own requests, and for a release under a timed approval its end time, use number and use limit.
- It cannot list timed approvals. The threat model says a grant offers "no way to name, list or extend one".

#### Finding 1: the overview would list timed approvals with their commands

- **What is new.** The view sketch in `[DES-UI]` shows each timed approval with its command, project and environment. A timed approval matches on exactly those facts, and a release under one is answered to the client without a prompt.
- **Why it matters.** Today a process that holds the bearer must already know the approved command to replay it. With the overview it could ask for the list and replay each row until the use limit. That turns "can replay a command it knows" into "can find every command that needs no prompt". It also contradicts the published sentence quoted above.
- **Proposed bound.** An approval row carries the project, the environment, the time left and the uses left. It carries no program and no argument. Recent activity carries the kind, the time, the project and the environment only. The waiting request keeps its command: it has no approval yet, and a second copy of it is answered `busy`.
- **Cost.** The view can no longer say which command a row covers. At most eight approvals are live, so project, environment and time left tell them apart in practice.
- **Either way** the threat model sentence must be reworded in task 8.1, because the overview lists approvals in some form.

#### Finding 2: the 20-byte floor of the exact scan bounds length, not guessability

- **What is new.** An equality check against bound values. The requester chooses the files, so it chooses the candidates. The answer names the line that matched.
- **Size of the check.** The bound is 16 MiB a scan. A candidate of 20 bytes and a line break is 21 bytes, so one approved scan can test about 800,000 candidates, which is close to 20 bits.
- **What the floor protects.** A random token of 20 or more characters. 20 bits of guessing does nothing against it.
- **What it does not protect.** A long value with a short unknown part. A synthetic example: `postgres://app:tulip7@db.example.test/shop` is 42 bytes, yet a requester who knows the pattern needs only the six characters of the password. Long phrases built from a small word list are in the same class.
- **Why the card does not help.** The card states the file count and the size. A person cannot tell a file of candidates from a project file by those two numbers.
- **Proposed bound.** Hits are shown on the desktop only: file, line and alias, with a button that copies that report. The CLI is answered with the number of files examined and the list of files skipped. It is not told whether anything matched. The person decides whether to pass the report on. This removes the check from the requester entirely and keeps the purpose of the scan, which is to tell the person where a vault value sits in a file.
- **Alternative.** Keep the answer as designed, lower the bound to 2 MiB (about 100,000 candidates), and state in the threat model that the exact scan is safe only for random tokens. This leaves the weakness for structured values.
- **Also needed in either form.** `not_compared` is a yes or no, not a count, so the answer does not reveal how many short values a project holds. The comparison reads every file to the end whether or not it has matched, so timing does not tell.

#### The exact scan as a file reader

The desktop reads files a requester names, and the desktop may hold folder permissions the terminal does not. The bound: no file content ever leaves the desktop, only positions. The reader must hold these rules, and task 6.4 should test each one:

- Each path is relative, has no `..` part and resolves inside the project folder. Every part of the path is opened without following links, not only the last.
- Only regular files are read. The kind is checked on the open handle, and the open does not block on a pipe or a device.
- A file over the size bound is skipped and listed. The total is counted on bytes read, not on sizes reported.
- The comparison runs off the interface thread and holds the bound values no longer than the scan.

#### The worktree offer

- **What a client learns.** That a folder is accepted as a linked worktree of a served project, with that project's name and aliases. `list_projects` already gives the name and the aliases. It can compute the template comparison itself.
- **What the two-way check proves.** That the folder is a real linked worktree of that repository. It does not prove the person made it. Any process of the same user can run the Git command that creates one, and that is the intended use: agents create their own worktrees.
- **What a confirmed offer grants.** The right to ask for a run in the new folder. Each run still asks. A timed approval is bound to its folder, so none carries over. The code in the new folder can differ from the source project's while the template is the same, and the run card names the folder.
- **Bounds.** The confirmation names the new folder as text the requester controls. Offers count toward the client limiter and use the single waiting slot, so a client cannot stack them.
- **Rules for the check**, for task 5.5:
  - Accept only an administrative folder that is a direct child of the served project's own `worktrees` folder inside its Git folder. This rejects a submodule, whose pointer has the same form.
  - Accept both absolute and relative forms of the two pointers, because newer Git versions can write relative ones.
  - Read both pointer files without following links and with a size bound. Compare canonical paths.
  - A served project whose own Git entry is a file is not a source.

#### Rules that hold for the overview in any form

- A poll never counts as user activity. The idle timer is reset only by key and pointer input in the desktop window today (`crates/oxidevault-app/src/app.rs`), and task 4.3 needs a test that keeps it so. A view left open must not keep a vault unlocked.
- While the vault is locked the overview is answered `locked` and carries no row, matching the lock screen, which shows a count and no command, path or key name.
- A decoy binding reads as a normal bound alias in the overview, in `describe` and in `check_bindings`. If any answer marked it, a client would simply avoid it.

**Progress**:

- [x] What each request tells a client, against the version 3 baseline
- [x] The limit that bounds each, and where the design's limit falls short
- [x] Open Question 12 updated, Open Question 15 added, design question 9 answered

**Decisions**:

- None is taken here. Findings 1 and 2 change approved design text if accepted, so they go to the maintainer at gate G0 as Open Questions 15 and 12. The Design and Tasks sections are approved again after any change.

**Notes**:

- **[ARL-D004.N1]** **[2026-12-13T11:21:46.000Z]** Limits of this analysis: it reads the design, the version 3 protocol types and the threat model. It did not test an implementation, and it does not cover the Git credential helper, which task 0.2 probes. `[limits]`
- **[ARL-D004.N2]** **[2026-12-13T11:21:46.000Z]** The 800,000 figure is 16,777,216 bytes divided by 21. A candidate longer than 20 bytes lowers it in proportion. `[evidence]`

**Related Files**: 10-agent-ready-local-access.md, docs/security/threat-model.md, crates/oxidevault-access/src/protocol.rs
**Participants**: @rixrix

### ARL-D005 - Task 0.4: dependency trees and the parser change

`status:active` `2026-12-13T11:32:28.000Z` `[phase-0, dependencies, cli]`

**Context**: Task 0.4 measures what each crate in `[DES-DEPS]` adds, and predicts what a `clap` parser does to the existing CLI tests. The probe ran with a subagent on an exported copy of the tree at `26c95b2`. The checkout was not changed.

**Summary**: Every pin exists and resolves under the workspace's Rust 1.89 minimum. No existing package changes version. The program that performs `run` gains no terminal-interface crate. No golden file changes under the new parser. Two statements in `[DES-DEPS]` are wrong and need correcting at gate G0.

#### Method and counting rule

- The proposed lines were added to the copied manifests, with a stub `oxidevault-tui` crate, and Cargo resolved the lock file. Nothing was built, run or tested, so no third-party build script ran.
- A count is the number of unique name and version pairs in `cargo tree -p <crate> --target <target> -e <edges> --prefix none`. It includes the crate itself and workspace crates. "Normal" includes procedural macros.
- The coordinator repeated the lock-file and macOS counts in the same copy and got the same numbers.

#### Measured trees

| Program and target | Before, normal | Before, with build | After, normal | After, with build |
| --- | --- | --- | --- | --- |
| `oxidevault-cli`, macOS arm64 | 29 | 31 | 45 | 48 |
| `oxidevault-cli`, Linux x86-64 | 22 | 23 | 40 | 42 |
| `oxidevault-cli`, Windows x86-64 | 18 | 18 | 37 | 38 |
| `oxidevault-tui`, macOS arm64 | New | New | 77 | 81 |
| `oxidevault-tui`, Linux x86-64 | New | New | 73 | 76 |
| `oxidevault-tui`, Windows x86-64 | New | New | 71 | 73 |

- **Lock file.** 877 packages before and 907 after: 29 third-party packages and the new workspace crate. No existing package changed version.
- **Separation.** `cargo tree -p oxidevault-cli -e all --target all` lists no `ratatui`, `crossterm`, `signal-hook` or `mio`. The second half of `[NFR-5]` holds.
- **CLI growth, 16 crates on macOS.** `clap`, `clap_builder`, `clap_lex`, `anstyle`, `strsim`, `clap_complete`, `terminal_size`, `unicode-width`, `data-encoding`, and `sha2` with its six dependencies `digest`, `block-buffer`, `crypto-common`, `generic-array`, `typenum` and `cpufeatures`, plus the build-time `version_check`. All but `clap_complete` and `terminal_size` were already in the lock file.
- **Duplicates.** The change adds one: `darling` 0.24.1 beside 0.20.11, reached only through the full-screen program.

#### Packages new to the lock file

| Group | Packages |
| --- | --- |
| CLI | `clap_complete` 4.6.12, `terminal_size` 0.4.4 |
| Full-screen drawing | `ratatui` 0.30.2, `ratatui-core` 0.1.2, `ratatui-crossterm` 0.1.2, `ratatui-widgets` 0.3.2, `kasuari` 0.4.13, `line-clipping` 0.3.8, `unicode-truncate` 2.0.1, `lru` 0.18.5, `compact_str` 0.9.1, `castaway` 0.2.4, `critical-section` 1.2.0 |
| Procedural macros and their support | `instability` 0.3.14, `indoc` 2.0.8, `darling` 0.24.1, `darling_core` 0.24.1, `darling_macro` 0.24.1 |
| Terminal input | `crossterm` 0.29.0, `crossterm_winapi` 0.9.1 (Windows only), `signal-hook` 0.3.18, `signal-hook-mio` 0.2.5 |
| Snapshot tests, development only | `insta` 1.49.0 |
| Locked but in no build graph | `approx`, `by_address`, `num_threads`, `palette`, `palette_derive`, `palette_math` |

- **Licences.** Every package is MIT, Apache-2.0 or both. `insta` and `approx` are Apache-2.0 only.
- **Build scripts and native code.** `signal-hook` is the only new package with a build script. It compiles C only under a feature that is off. No new package declares a native library link.
- **Minimum Rust.** The highest is 1.88, for `ratatui` and its parts. The workspace requires 1.89.

#### Corrections for `[DES-DEPS]` and `[NFR-5]` at gate G0

- `clap` is in the lock file today only as an unused optional dependency of the benchmark tool. No program compiles it, so it is new to what gets built.
- `signal-hook` adds two lock entries, `signal-hook` and `signal-hook-mio`. The table says it adds none. Pin it at `=0.3.18`.
- Six optional packages of the drawing crate enter the lock file and no build graph. `[NFR-5]` should speak of the build graph, or name them.

#### What an implementer must update

- There is no automated licence check. `THIRD_PARTY_NOTICES.txt` is maintained by hand from the lock file and needs every new package, including an Apache-2.0-only group if none exists.
- The bundle and packaging scripts list programs by name. `[NFR-7]` needs `oxidevault-tui` added to them.

#### Parser prediction

- **Golden files.** None of the 41 holds help, a usage error or parser output. They come from `status`, `check`, `setup` and `projects` runs. None should change.
- **Tests that hold with care.** The help tests and the unknown-input test pass if help stays hand-written and usage errors keep the `--help` hint.
- **Two traps.**
  - A test passes `-lead` as an environment name and expects the project's own "invalid environment name" error. The `--env` option must accept a value that starts with a hyphen, and the project's own check must stay.
  - Help wins over any other bad argument today. A scan for `-h` and `--help` before the parser runs keeps that.
- **How to keep exit 2 and standard error.** Use the parser's non-exiting entry point and map every error kind to the project's own usage failure. The parser never prints.
- **Child arguments.** A last positional of operating-system strings after `--` keeps bytes and option-like arguments untouched. No test covers non-UTF-8 arguments today, so task 4.1 adds one.
- **Colour.** The parser's colour feature stays off, and messages are built from the error kind, so the project's own colour rule decides.
- **Intended changes.** "Unknown or repeated option" splits into two clearer messages that name the option. `--option=value` forms become valid.

**Progress**:

- [x] Tree counts and licences for the CLI and the full-screen program, and the new lock-file packages by name
- [x] Golden-file prediction under the new parser
- [x] Open Question 7 updated with the measured list

**Decisions**:

- None is taken here. The pins and the corrections go to the maintainer at gate G0 as Open Question 7.

**Notes**:

- **[ARL-D005.N1]** **[2026-12-13T11:32:28.000Z]** Limits: the parser findings come from reading the parser's source at the pinned version, not from running it. Resolution was measured on one day against one registry state. Nothing was compiled, so build time and binary size are unmeasured. `[limits]`

**Related Files**: 10-agent-ready-local-access.md, Cargo.lock, THIRD_PARTY_NOTICES.txt, crates/oxidevault-cli/tests/guide.rs
**Participants**: @rixrix

### ARL-D006 - Task 0.3, browser part: a shortcut and a context menu as fill gestures

`status:active` `2026-12-13T11:38:58.000Z` `[phase-0, extension]`

**Context**: Task 0.3 asks whether an extension command and a context-menu click grant `activeTab` and allow the existing page probe on Chromium and on Firefox, with no host permission and no content script. The probe ran with a subagent on a copy of `extensions/browser` outside the checkout, in browsers started with fresh profiles and closed afterwards. No package was added.

**Summary**: Both browsers document the grant for both gestures. The manifest change builds cleanly for both targets. A real command fired on Firefox and the page probe passed. The Chromium command, and the menu click on both browsers, could not be triggered by automation and remain attended checks. The probe also found one design gap: the handlers must use the tab the gesture names.

#### Documentation

| Browser | Source | What it says |
| --- | --- | --- |
| Chrome | <https://developer.chrome.com/docs/extensions/develop/concepts/activeTab> | The gestures that grant `activeTab` include a keyboard shortcut from the commands API and a context-menu item. The grant lasts until the tab navigates or closes. |
| Firefox | <https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/activeTab_permission> | The same two gestures are listed. The grant ends when a new document loads in the tab. |

- **Permission.** Chrome needs `contextMenus`. Firefox documents `menus` and accepts `contextMenus` as an alias. The `commands` manifest key needs no permission.
- **`_execute_action`** behaves as a click on the toolbar button, so it opens the popup and never reaches a command handler. A fill needs its own named command.
- **Shortcut limits.** Chrome allows four suggested shortcuts. The system and the browser win over an extension's key. The person can rebind on the browser's own shortcuts page.
- **Menu creation** belongs in the install event, for a service worker and for an event page.

#### Manifest

- The change is one permission, `contextMenus`, and a `commands` block with two entries.
- Both targets were built with the pinned WXT. The coordinator read both built manifests: five permissions, no host permission, no `content_scripts`, and the same content security policy as today.

#### What was observed

| Browser | Check | Result |
| --- | --- | --- |
| Chrome for Testing 156 | Both commands and both listeners are registered | Observed |
| Chrome for Testing 156 | Page probe with no gesture | Fails: the tab's address is hidden |
| Chrome for Testing 156 | Page probe after the toolbar gesture | Passes |
| Chrome for Testing 156 | Command and menu click | Not triggered. Automation has no hook for either. |
| Firefox 162 | Both commands are registered | Observed |
| Firefox 162 | Command fired through the browser's own key element, with no earlier gesture | The handler ran and the page probe passed |
| Firefox 162 | Menu click | Not tried |

#### Findings for the design

- **Use the gesture's tab.** `fill()` in `entrypoints/background.ts` takes no argument and asks for the active tab of the last focused window. Without a grant that tab's address is hidden, and a tab switch between the gesture and the query names a different tab. A command handler and a menu handler each receive the tab the gesture happened on, and must pass it in. `[DES-EXT]` does not say this yet.
- **The popup is not needed.** Nothing in the fill path sends a message to the popup. The popup's one-time read of the active tab only feeds its own display.
- **State is lost when the background stops.** The current operation and the last result are plain variables. Only the pairing credential is stored. A popup opened after a command can show "idle" for a fill that was denied. The outcome of a command needs the badge, and a stored state word if the popup is to show it. A state word is not a value and no field value is stored.
- **A message port does not keep the background alive.** Chrome's lifecycle page says that opening a port does not reset the idle timer. Messages on it do. The popup must reconnect on disconnect and the background must send state on connect. How a port affects Firefox's event page was not found in its documentation.
- **A fill in progress stays alive** through the open native-messaging port, as it does today.

#### Attended steps that remain, about five minutes for each browser

1. Load the built extension in a fresh profile and open the fixture login page over HTTPS.
2. Click into the password field and press the fill shortcut. The desktop card must appear, and no character may be typed into the field.
3. Right-click the page, then the user name field, and choose the fill item. The desktop card must appear each time.
4. Confirm that the browser's shortcuts page lists both shortcuts and that the popup shortcut opens the popup.
5. Start a fill by shortcut, switch tabs before approving, and confirm that the fill targets the first tab or is refused.

A script on the page must not be able to start a fill. Task 3.1 should add a test in which the fixture page sends itself the shortcut's key event and no request reaches the native host.

**Progress**:

- [x] Documentation for both gestures on both browsers
- [x] Manifest change built for both targets, with no content script and an unchanged policy
- [x] Command observed on Firefox
- [ ] Command on Chromium, attended
- [ ] Menu click on Chromium and Firefox, attended

**Decisions**:

- None is taken here. Open Question 13 and the tab rule go to the maintainer at gate G0.

**Notes**:

- **[ARL-D006.N1]** **[2026-12-13T11:38:58.000Z]** Limits: the Firefox command was fired through the browser's own key element, not a physical key press. No menu click was exercised. Focus in a password field was not tested. The native host and the desktop took no part. The machine was under heavy load, and the Firefox helpers needed longer timeouts than their defaults. `[limits]`
- **[ARL-D006.N2]** **[2026-12-13T11:38:58.000Z]** The suggested shortcuts in the probe were Alt+Shift+F for the fill and Alt+Shift+O for the popup. On macOS, Option with Shift and a letter types a character in a text field, which is why attended step 2 checks the field. `[risk]`

**Related Files**: 10-agent-ready-local-access.md, extensions/browser/wxt.config.ts, extensions/browser/entrypoints/background.ts, extensions/browser/entrypoints/popup/main.ts
**Participants**: @rixrix

### ARL-D007 - Tasks 0.1 and 0.2: clock, entry revision, logout signal and Git helper

`status:active` `2026-12-13T11:49:17.000Z` `[phase-0, platform, security]`

**Context**: Tasks 0.1 and 0.2 probe the platform facts the debt gate and the Git helper depend on. The probe ran with a subagent on macOS 26 arm64 with Git 2.50.1 (Apple Git-155). Scratch code lived outside the checkout. The machine was not put to sleep, its clock was not changed and nobody was logged out.

**Summary**: The clock question is answered. The core has no per-entry revision, so the debt gate must add one. The logout notification cannot be registered without `unsafe` code, which the workspace forbids. Git hands a released credential to every other configured helper after a successful operation, which contradicts `[FR-10]` as written.

#### Clock, for `[FR-1]`

| Clock | Counts sleep | Follows wall-clock adjustment |
| --- | --- | --- |
| `CLOCK_MONOTONIC_RAW` | Yes | No |
| `CLOCK_MONOTONIC` | Yes | Yes |
| `CLOCK_UPTIME_RAW`, and Rust's `Instant` on this platform | No | No |

- **Measurement.** On a machine up for 24 days, the two monotonic clocks read 8.4 days more than the uptime clock, which is the time spent asleep. `CLOCK_MONOTONIC` equalled the wall clock minus the boot time to a microsecond and stood 4.99 s from `CLOCK_MONOTONIC_RAW`, so it follows the adjusted wall clock and the raw clock does not.
- **Access.** `nix` 0.32.0 reads it through its safe `clock_gettime` under the `time` feature, which adds no crate. The named constant is not defined for Apple targets, so the identifier is built from the raw value with the safe `ClockId::from_raw`. A scratch program compiled and ran under `forbid(unsafe_code)`, and an invalid identifier returned an error.
- **Smallest change.** The grant clock is already injected. Read the raw clock in `grants::Continuous`, and let the source return no value on a failed read so that a failure ends approvals.
- **Limit.** A set-back wall clock was not tested on the real clock, because that needs a system change. The manual page states that the raw clock is unaffected by time adjustments. The injected source covers the case in tests.

#### Entry revision, for `[FR-2]`

- **None exists.** The broker sees an entry's identifier, title, address, field names and one field value at a time.
- **Caught today.** A change to the bound field's value, by salted digest, and recycle, delete and expiry.
- **Not caught.** A move to another group, an edit to another field, and changes to tags and attachments.
- **Why timestamps are not enough.** They are whole seconds, a move leaves the modification time unchanged, and moving a containing group touches no entry time.
- **Smallest addition.** One function in the core's access projection that returns an opaque, comparable digest over the entry's ancestor groups, times, expiry, tags, fields and attachments. It must derive from vault content and not from a counter in memory, because an approval can outlast a lock and be compared after a reopen.
- **Rule for the digest.** It covers secret fields, so it is salted for each approval and held in memory only, as the existing field digest is.

#### Logout and user switching, for `[FR-3]`

- **The notifications** are the workspace's session-resign-active and will-power-off notifications, on the workspace's own notification centre.
- **Blocked.** At the pinned bindings, every way to register an observer is an `unsafe` function. Scratch builds under `forbid(unsafe_code)` failed. The interface toolkit offers only quit, sleep and wake hooks.
- **Today.** Quit ends approvals. A logout that terminates the app is recorded as quit. A user switch does nothing.
- **Test.** The handler `Access::logout()` already exists and tests call it directly.
- **Safe alternative, unverified.** Compare the owner of the console device with the app's own user on the existing two-second recheck. They are equal while the session is in front. What happens on a switch needs an attended check.

#### Git credential helper, for `[FR-10]`

| Case | What the helper receives on `get` |
| --- | --- |
| Default | Protocol and host |
| With `credential.useHttpPath` | Also the repository path |
| An address with a user name | Also the user name |
| A real fetch or push | Also capability lines and the server's authentication challenge. The host carries the port. |

- **The operation is never sent.** Fetch and push send identical input.
- **Order of calls.** One `get` after the server refuses. `store`, with the password, after success. `erase` after a rejected credential.
- **Fall-through.** Printing nothing and exiting 0 makes Git ask the next helper.
- **Contradiction with `[FR-10]`.** After a success Git sends `store`, with the password, to every configured helper. The Git that ships with the system tools configures the system keychain helper by default, which the coordinator confirmed. A token released for one operation would be saved there. An empty host-scoped helper line placed before ours limited the calls to our helper in the probe.
- **Limit.** Real transfers ran over loopback HTTP, not HTTPS.

#### What this changes, for gate G0

- **`[FR-3]`** needs a decision: the console-owner check with an attended test, or logout stays recorded as quit and a user switch stays a stated limit. An exception to the `unsafe` rule is the third option and is not proposed.
- **`[FR-10]`** needs three corrections. Setup writes a host-scoped helper list that starts empty, and `doctor` checks it. The request and the card drop the operation. The host comparison allows for a port.
- **`[DES-SEC]` and `[DES-DATA]`.** The entry revision is new work in the core. The end reason for logout already exists. Only the entry-change reason is new.

**Progress**:

- [x] Clock that counts sleep and ignores wall-clock adjustment, with the measurement
- [x] Entry revision: none exists, with the smallest addition
- [x] Logout and user-switch notifications, and how a test drives the handler
- [x] What Git sends a helper, with and without the path setting
- [x] Open Question 1 updated, Open Questions 16 and 17 added

**Decisions**:

- None is taken here. Open Questions 1, 16 and 17 go to the maintainer at gate G0.

**Notes**:

- **[ARL-D007.N1]** **[2026-12-13T11:49:17.000Z]** The coordinator checked these claims against the sources: the raw clock constant is absent for Apple targets in `nix` 0.32.0 and `from_raw` is a safe constant function; the workspace lint is `unsafe_code = "forbid"`; `Access::logout()` exists; Git reports the system keychain helper with the person's own configuration excluded. `[evidence]`
- **[ARL-D007.N2]** **[2026-12-13T11:49:17.000Z]** Not observed: a real logout, a real user switch, a wall clock set back, and a transfer over HTTPS. `[limits]`

**Related Files**: 10-agent-ready-local-access.md, crates/oxidevault-app/src/access/grants.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-core/src/service.rs
**Participants**: @rixrix

### ARL-D008 - Gate G0: decisions on the probe results

`status:active` `2026-12-13T11:58:30.000Z` `[gate, decision, security]`

**Context**: Phase 0 raised seven decisions and left eight open questions on their proposed defaults. The maintainer answered on 2026-12-13: "let's follow security standard, and I'll take your recommendations, we need this documented properly and clearly". This entry is the record of what was decided, why, and what each decision changes. The brief is at version 2.1 with the changes applied.

**Summary**: Every open question that carried a proposal is resolved as proposed, except Open Question 9, which waits for the desktop component probe. Four decisions change what the sprint builds. Each one takes the stricter option. The debt gate, Phase 1, is clear to start.

#### Decisions that change the design

| Open Question | Decision | Why | What it changes |
| --- | --- | --- | --- |
| 15, overview rows | A timed approval's row carries project, environment, time left and uses left. It carries no command. | A process holding a paired client's bearer could otherwise list every command that needs no prompt and replay each. The threat model says a client cannot list approvals. | `[FR-27]`, the view sketch, `[DES-TUI]`, `[DES-SEC]`, task 4.3 |
| 12, exact scan | Matches are shown on the desktop only. The CLI is told which files were examined and skipped. | The requester chooses the files, so a match report is a guessing aid: about 800,000 candidates a scan. A length floor does not protect a long value with a short unknown part. | `[FR-29]`, `[DES-GUARD]`, `[DES-API]`, `[DES-SEC]`, task 6.4 |
| 16, logout and user switch | Quit covers logout. A user switch is detected by comparing the console device's owner with the app's user. No exception to the `unsafe` rule. | The system notification cannot be registered without `unsafe` code. The workspace forbids it, and one exception weakens the rule for every later change. | `[FR-3]`, `[DES-SEC]`, task 1.3 |
| 17, Git helper | Setup writes a helper list for the bound host that starts empty. `doctor` checks it. The card shows no operation. A binding may name a port, compared exactly. | Git offers a released credential to every configured helper after a success, and the system Git configures the keychain helper by default. Git never tells a helper the operation. | `[FR-10]`, `[DES-API]`, `[DES-SEC]`, tasks 7.1 and 7.2 |

#### Decisions that confirm the design

| Open Question | Decision | Evidence |
| --- | --- | --- |
| 1, clock | `CLOCK_MONOTONIC_RAW` through the safe `clock_gettime` of `nix`. A failed read ends the approval. | `ARL-D007` |
| 7, crates | The pins are approved as measured. `signal-hook` is pinned at `=0.3.18`. Two wrong statements in `[DES-DEPS]` are corrected. | `ARL-D005` |
| 13, extension permission | `contextMenus` is accepted, with a build test for the permission list, the absence of a content script and the content security policy. | `ARL-D006` |
| 2, 3 | Output masking is accepted as best-effort with stated limits, and with it the second launch mode for piped output. | Proposed default |
| 4 | 30 requests a minute for each client, and a 5-minute pause after 3 denials in a row. | Proposed default |
| 6 | Any change to a covered entry ends the approval. | Proposed default |
| 8 | The interface principle is reworded in task 8.1. | Proposed default |
| 10, 11 | Enter moves to the detail. The full-screen view stays read-only. | Proposed default |
| 14 | Three pull requests: the debt gate, Part A, Part B. | Proposed default |

#### Other changes the probes required

- **Entry revision.** The core has none, so task 1.3 now adds one to the access projection. `[DES-SEC]` says what it covers and that it is salted and held in memory only.
- **Gesture tab.** A shortcut or menu handler acts on the tab its gesture names. `[DES-SEC]` and task 3.1 say so, and task 3.1 gains a test that a page cannot start a fill with a key event it sends itself.
- **Background state.** The outcome of a fill started without the popup is kept as a state word, so the badge and a later popup can show it.
- **Notices and advisories.** The repository has no automated licence or advisory check. Each new package goes into `THIRD_PARTY_NOTICES.txt`, and the task that adds a crate records a dated advisory lookup.

#### How this follows the project's security guides

- **Trust boundary first.** Each change above is stated against the boundary it touches: the paired client, the requester's files, the session and Git's helper chain. `docs/security/threat-model.md` is updated with the code in task 8.1, and the sentence on listing approvals stays true.
- **Fail closed.** A clock that cannot be read, a revision that cannot be computed and a history record that cannot be written each end the approval.
- **No secret in output.** No new answer carries a value. The revision digest covers secret fields and never leaves memory.
- **Lints stay in force.** No `unsafe` exception is taken.
- **Evidence.** Each security-relevant task pairs its change with a negative test. Phase 8 keeps the independent review. Attended checks are named as attended and only the maintainer marks them done.
- **Dependencies.** Each crate has a recorded reason, a permissive licence and the maintainer's agreement, as `docs/agents/rust.md` requires.

#### Still open after this gate

- Open Question 9 and the desktop half of task 0.3: the component probe has not reported.
- The attended browser steps of `ARL-D006`: the Chromium command and the menu click on both browsers.
- An attended user switch, in task 1.3.

**Progress**:

- [x] Decisions applied to requirements, acceptance criteria, design and tasks
- [x] Open Questions 1 to 8 and 10 to 17 resolved in the brief
- [x] Brief at version 2.1, with Spec, Design and Tasks approved by the maintainer's instruction above
- [ ] Open Question 9

**Decisions**:

- As tabled above. Decided by the maintainer on 2026-12-13.

**Notes**:

- **[ARL-D008.N1]** **[2026-12-13T11:58:30.000Z]** The coordinator read "I'll take your recommendations" as covering every open question that carried a proposal, including the eight that were not discussed one by one. They are listed in the second table so that any of them can be reopened. `[interpretation]`
- **[ARL-D008.N2]** **[2026-12-13T11:58:30.000Z]** Requirement and design identifiers are unchanged. Tasks 1.3, 3.1, 4.3, 6.4, 7.1 and 7.2 gained criteria. No task was renumbered. `[traceability]`

**Related Files**: 10-agent-ready-local-access.md, docs/security/threat-model.md, docs/agents/security.md, docs/agents/rust.md
**Participants**: @rixrix

### ARL-D009 - Task 0.3, desktop part: interface components at the pinned version

`status:active` `2026-12-13T12:01:22.000Z` `[phase-0, desktop, accessibility]`

**Context**: Task 0.3 asks whether each component `[DES-DESKTOP]` relies on works as needed at the pinned toolkit versions, and whether accessibility labels reach the screen reader. The probe ran with a subagent in scratch crates outside the checkout, with the app's own dependency lines and lock file. It used the toolkit's headless test window. No real window was opened and no screen reader was used.

**Summary**: Every component exists, compiles and renders at the pinned versions. Three need a workaround inside the same library. Two findings change how Part A is built: where the palette is drawn, and how a notification is announced. Whether the screen reader speaks a label is still an attended check.

#### Components

| Component | Verdict | What the test showed | Workaround |
| --- | --- | --- | --- |
| Command palette | Works with a workaround | A key binding opens it, groups show, typing filters, Enter runs the callback, Escape clears and then closes | Own matcher, own sub-actions, and drawn inside the shell (below) |
| Notification | Works with a workaround | One notification stayed the same object over 24 ticks, was removed from code, and its action button ran | The countdown is a child view, because title and message cannot change after showing |
| Resizable panes | Works as needed | Sizes clamped to their minimum and maximum, one event for each drag, stored widths restored | None |
| Slider | Works as needed | A click gave a whole number | Values are floating point. Setting a value from code sends no event. |
| Settings page | Works as needed | A clicked switch wrote to the app's own state | Select values are text. Numbers are floating point. |
| Key hint | Works as needed | A binding rendered as its key symbols | None |
| Live region and labels | Works with a workaround | A label reaches the accessibility node data | A notification is an alert node with no label (below) |
| Theme mode | Works with a workaround | Dark was forced while the window reported light | The app's appearance observer switches it back unless it is gated on the preference |

#### Findings that change Part A

- **Palette placement.** `[DES-DESKTOP]` has palette rows dispatch the app's existing actions. From a root dialog a row's action did not reach a handler on the shell. Drawn inside the shell's own element tree, it did.
- **Palette matching.** The built-in filter is a case-insensitive substring match over label and keywords, with no hook. Turning it off and supplying filtered rows from a query callback worked.
- **Palette sub-actions.** None are built in. A footer that reads the highlighted row showed the hints, and an action handler on a wrapper ran copy for that row.
- **Notifications are silent.** A notification does not announce its text. The text must be mirrored into a live region.
- **Icon buttons have no name.** The app's icon-button helper sets a tooltip only, which becomes a description.
- **One action table fits.** A row holding the action, its label, its keys and its context fed the key map, the menus, a tooltip, a palette row and a key hint in one passing test. List navigation keys must become actions bound in a key context to appear in it. The app uses no key context today.

#### Accessibility: what a test can and cannot prove

- The headless window builds no accessibility tree by itself. The toolkit's base crate has a test-support feature that lists a window's nodes. In the probe it reported a tooltip-only button as unnamed and passed a named one. It does not see live regions.
- Using it means a direct development dependency on that base crate, which adds four lock-file entries outside the approved list. This is Open Question 18. The proposal avoids it: the helper requires a name, so an unnamed control cannot be built.
- **Attended check.** Start the development app, turn the system screen reader on, and move to the request card's progress bar, a local access table and an icon-only button. Note for each whether a name is spoken or only the control's kind.

#### Commands and results

- Main scratch crate, with the app's exact dependency lines: `cargo test --locked --offline`, 12 tests passed.
- Second scratch crate, for the node listing: `cargo test --locked --offline`, 3 tests passed, after a lock step that needed the registry index.

**Progress**:

- [x] Each component recorded with its verdict and workaround
- [x] Open Question 9 resolved, Open Question 18 added, design question 5 answered
- [x] `[DES-DESKTOP]` lists the constraints
- [ ] Screen reader speaks a label, attended

**Decisions**:

- Open Question 9 is resolved as proposed, to stay on the pinned toolkit, under the maintainer's instruction recorded in `ARL-D008`. The probe supports it.
- Open Question 18 is open with a proposal.

**Notes**:

- **[ARL-D009.N1]** **[2026-12-13T12:01:22.000Z]** Limits: the results are the probe's own test runs in a headless window. The coordinator confirmed the scratch tests exist and checked two source claims, and did not run the tests again, because a first build took 26 minutes. No real window, no pointer and no screen reader took part. `[limits]`
- **[ARL-D009.N2]** **[2026-12-13T12:01:22.000Z]** The second scratch crate's lock step downloaded three crate archives of the toolkit's base crate into the local registry cache. They were not compiled, and they are in no lock file of the checkout. `[deviation]`
- **[ARL-D009.N3]** **[2026-12-13T12:01:22.000Z]** Two more traps for the implementer: showing a notification again under the same identifier creates a new one and replays its entry animation, and adding an action button turns automatic hiding off. `[risk]`

**Related Files**: 10-agent-ready-local-access.md, crates/oxidevault-app/src/actions.rs, crates/oxidevault-app/src/theme.rs, crates/oxidevault-app/src/shell.rs
**Participants**: @rixrix

### ARL-D010 - Agent-led acceptance run added to Phase 8

`status:active` `2026-12-13T12:24:08.000Z` `[scope, testing]`

**Context**: The maintainer asked on 2026-12-13 to add, among the last tasks and as part of the end-to-end work, agent-led acceptance testing of the desktop, the browser extension and the CLI.

**Summary**: The brief is at version 2.2. It gains requirement `[NFR-8]`, an acceptance criterion, a design entry under `[DES-TEST]` and task group 8.3. The attended qualification moves from 8.3 to 8.4 so that the task numbers follow the order of work.

**Decisions**:

- **Order.** Automated checks and the independent review in 8.2, then the agent-led run in 8.3, then the maintainer's attended run in 8.4. The agent-led run finds what it can before a person's time is spent.
- **Who runs it.** An agent that did not write the code, working from the walkthrough and the acceptance list only. A step it cannot follow is a documentation defect.
- **How it approves.** The agent plays the person at the desktop and answers cards through the real window. The product gains no flag, request or build setting that approves for a person. This keeps the rule that a terminal cannot approve its own request.
- **Isolation.** A copy of the synthetic vault, a throwaway home and local access folder, fresh browser profiles and a scratch project.
- **What it does not replace.** The independent review, the attended run and the screen-reader pass.

**Notes**:

- **[ARL-D010.N1]** **[2026-12-13T12:24:08.000Z]** Task 8.3 had no reference outside its own heading, so the renumbering to 8.4 breaks no link. Requirement and design identifiers are unchanged. `[traceability]`
- **[ARL-D010.N2]** **[2026-12-13T12:24:08.000Z]** The maintainer's instruction added the scope, so Spec, Design and Tasks stay approved at version 2.2. `[approval]`

**Related Files**: 10-agent-ready-local-access.md, fixtures/local-access/README.md
**Participants**: @rixrix

### ARL-D011 - Phase 1, first wave: entry revision and protocol version 4

`status:active` `2026-12-13T12:54:21.000Z` `[phase-1, implementation, protocol]`

**Context**: The first wave of the debt gate ran as two subagents on separate crates: the core half of task 1.3 and task 1.1. The coordinator read the new core module and settled the contract points task 1.1 raised. Nothing is committed.

**Summary**: The core has a salted, content-derived entry revision. The access crate speaks protocol version 4 with every request, answer and code of `[DES-API]`. Seven contract points are settled below and go back to the implementer before the contract is frozen at gate G1. The browser extension still speaks version 3 and must move in this phase.

#### Entry revision, core half of task 1.3

- `access_entry_revision(id, salt, at)` in `crates/oxidevault-core`, with a new module `revision.rs`. The digest covers the entry's identifier, its chain of groups to the root, the recycle-bin state, its times and expiry, tags, every field and attachment, icon and colours, auto-type and custom data. Each item is length-prefixed.
- Left out on purpose: history versions, the last access time and usage count, and group names.
- A salt under 16 bytes is refused. Equality is constant-time, and `Debug` prints a placeholder.
- The implementer reports: clippy clean, 228 crate tests passed with 9 new, documentation built without warnings.
- **Limits.** The hasher's internal buffer is not wiped, as with the app's existing field digest. A chain of moves that returns to the start within one second could give an equal revision.

#### Protocol version 4, task 1.1

- New requests `describe`, `doctor_probe`, `client_overview`, `scan_exact`, `worktree_offer` and `git_credential`. New codes `declined`, `client_limited` and `cooling_down`, each with a wait. `authenticate` carries a build identifier and `prepare_fill` carries the fields it wants.
- A new fixture and `contract_v4.rs`. The version 3 fixture is unchanged. The version 2 and 3 contract tests now read the version 4 fixture, as at the last bump.
- Mechanical changes outside the crate keep the workspace compiling: the broker answers a new request with the existing wrong-capability refusal, and refuses a fill that asks for one field, so a single-field step can never receive both.
- The implementer reports: format and clippy clean, the access, CLI and native-host tests pass, and the desktop test targets it touched pass. One desktop target, `many_projects`, timed out in a parallel run on a busy machine and passed one test at a time.

#### Contract points settled by the coordinator

| Point | Decision | Why |
| --- | --- | --- |
| Naming both versions in a refusal | A refusal to a frame of version 4 or later carries the desktop's version. A version 3 frame gets today's refusal. | A version 3 client rejects unknown members, so the old shape must stay. `[NFR-2]` is reworded to match what can be true. |
| `doctor_probe` before pairing | Allowed. An unpaired peer learns the protocol version and the build, and nothing about the vault. | Without it the probe could never report "not paired". An unpaired process must not learn the vault's state. |
| Project in `doctor_probe` | The request may name a project and environment. The project state is answered only then, and only to a pair. | The answer had a project with nothing saying which. |
| Overview too large for one message | The answer carries `truncated`, and rows are left out to fit. | A full overview can exceed the message limit and would fail to send. |
| Skipped paths in a scan | Each carries a reason. No reason depends on a match. | The person needs to know why a file was not compared. |
| `paused` and activity rows | `paused` means this client. Activity rows carry an outcome. | The view must show approved, covered and denied, which the client already learns from its own replies. |
| Git credential answer | Its own member, distinct from the login answer. | Two secret-bearing answers of the same shape invite a mix-up between a fill and a Git request. |

#### Carried into the next wave

- The desktop's answer to `authenticate` does not carry its build yet, and the CLI sends its package version as the build.
- The "Sprint 09 journal opens unchanged" test belongs in the desktop's store, where the journal is parsed.
- The extension moves to version 4 with the build and the fields member, so that fills keep working against a version 4 desktop.

**Notes**:

- **[ARL-D011.N1]** **[2026-12-13T12:54:21.000Z]** The test results above are the implementers' own runs. The coordinator read the core module and did not run the suites again. The full project check runs once at the end of the phase on a quieter machine. `[limits]`

**Related Files**: 10-agent-ready-local-access.md, crates/oxidevault-core/src/revision.rs, crates/oxidevault-access/src/protocol.rs, crates/oxidevault-access/tests/contract_v4.rs
**Participants**: @rixrix

### ARL-D012 - Exit status for a limited or cooling-down client

`status:active` `2026-12-13T13:04:41.000Z` `[phase-1, cli, correction]`

**Context**: `[DES-API]` and `[DES-ERR]` gave `client_limited` and `cooling_down` exit status 5. The CLI implementer stopped before changing anything, because status 5 already means a transport, launch or provider failure in the merged CLI, and a test asserts it.

**Decision**: The two codes exit with status 7. Statuses 0 and 2 to 5 keep their meanings, and 6 stays reserved for a `guard` or `scan` finding.

**Why**:

- A script or an agent hook reads the status to choose between "wait and ask again" and "something is broken". Sharing 5 would hide that difference.
- `[FR-25]` keeps existing exit codes unchanged. A new number changes none.
- Status 3, the existing "unavailable" status, was the other candidate. A paused client must stop for a stated time, which is a stronger instruction than "try again", so it gets its own number.

**Notes**:

- **[ARL-D012.N1]** **[2026-12-13T13:04:41.000Z]** The brief stays at version 2.3. `[DES-API]` and two rows of `[DES-ERR]` are corrected. No requirement text names the number. `[traceability]`

**Related Files**: 10-agent-ready-local-access.md, crates/oxidevault-cli/src/main.rs
**Participants**: @rixrix

### ARL-D013 - Phase 1 second wave, independent review and the rollback correction

`status:active` `2026-12-13T15:15:17.000Z` `[phase-1, review, rollback, evidence]`

**Context**: The second wave built the broker and client halves of the debt gate. An independent reviewer that wrote none of the code then read every uncommitted change, read-only.

**Summary**: The reviewer found no high or critical defect in the compare-before-release, clock, user-switch, decoder or client code. Its most serious finding is that the design's rollback promise was false. The design is corrected in version 2.4, and three implementers are closing the remaining findings.

**Progress**:

- [x] Grant clock on the raw monotonic clock; a failed or backward reading ends the approvals it was asked about (task 1.2).
- [x] Entry revisions captured at approval under a fresh 32-byte salt and compared before each release; compared again at unlock and reopen before anything is served (task 1.3).
- [x] Console-owner check on the recheck interval; a difference or an unreadable owner ends every approval and closes the endpoint; only **Turn on** reopens it (task 1.3).
- [x] `declined` with the remaining wait during a folder's quiet period, in the broker and the CLI (task 1.4).
- [x] End reason `entry_changed`; `authenticate` answered with `Session`; both clients require it.
- [x] "A journal written by the Sprint 09 build opens unchanged" test beside `Store::open`.
- [ ] Review findings 2, 3 and 6, the four partial negative tests of task 1.5, and task 1.6: in progress.
- [ ] Full project check: not yet run.

**Decisions**:

| Subject | Decision | Why |
| --- | --- | --- |
| Rollback | The journal is forward-only. `[DES-ROLLOUT]` and `[DES-DATA]` now say that the Sprint 09 build refuses a journal holding a record it does not know, and that recovery is to remove the journal and pair again. | The reviewer read the Sprint 09 store: every journal type refuses unknown values, the screen offers no reset, and the same holds for the bindings Part B adds. The promise could not be kept for the sprint in any case. |
| End reason on disk | `entry_changed` is written as itself. The alternative, writing `binding_changed` to stay readable by the older build, is rejected. | The history is the audit record. It should state the true reason an approval ended. The failure after a rollback is closed: nothing is released. |
| Older-desktop message | The wording replaces "unsupported protocol version" in every command, and one existing expected-output file changes. The `next_step` text in `status --json` changes with it; the document's shape does not. | `[NFR-2]` asks for this wording. It appears only on a version mismatch. |
| Idle suspension | Kept approvals are compared during idle suspension, where the vault is readable. | Stricter than the brief. Before, an edit made during idle was never compared. |
| Review finding 4 | Accepted as a limit. | A test cannot show that a clock ignores wall-clock changes without changing the system clock. The attended sleep check covers it. |
| Review finding 5 | Accepted as a limit, stated in the threat model. | A user switch is detected within the two-second recheck. |

**Notes**:

- **[ARL-D013.N1]** **[2026-12-13T15:15:17.000Z]** Review findings: (1) high, rollback, corrected in the design as above; (2) medium, a save during idle suspension ends every kept approval, availability only, fix in progress; (3) medium, no broker test sends the six version 4 operations or a single-field `prepare_fill`, tests in progress; (4) low, the wall-clock test cannot fail if the clock source is reverted; (5) low, up to two seconds of requests after a user switch; (6) low, the auto-type order unit test does not test order, fix in progress; (7) low, the threat model still says version 3, update in progress. `[review]`
- **[ARL-D013.N2]** **[2026-12-13T15:15:17.000Z]** Evidence run by the coordinator: `cargo test --locked -p oxidevault-app --no-fail-fast` on macOS arm64. Library 178 passed and 1 ignored. Every integration target passed except `many_projects`, 3 of 8, in a run that shared the machine with the review. Its failures are 20-second waits. A single-threaded rerun is pending, and the failures are unexplained until it reports. `cargo fmt --all -- --check` is clean and `Cargo.lock` is unchanged. `[evidence]`
- **[ARL-D013.N3]** **[2026-12-13T15:15:17.000Z]** Evidence reported by implementers and not rerun by the coordinator: the access crate's tests (`contract_v4` 18, `contract_v3` 11, `contract_v2` 8, `scripted_broker` 4), the CLI crate 63 and the native host 10, all passing; clippy clean on the access, app, CLI and native-host crates. `[evidence]`
- **[ARL-D013.N4]** **[2026-12-13T15:15:17.000Z]** Not verified: the Intel macOS lint (the installed toolchain lacks the target); a real user switch; a real sleep past an approval's end; the extension smoke tests; the full project check. `[limits]`
- **[ARL-D013.N5]** **[2026-12-13T15:15:17.000Z]** The brief is at version 2.4. The correction changes approved Design text after approval. The approvals are left as they are and the change is put to the maintainer. `[traceability]`
- **[ARL-D013.N6]** **[2026-12-13T15:15:17.000Z]** Follow-up proposal, not in this sprint's scope: a later release could read an unknown end reason as "unknown" so that a newer journal stays readable by it. Pairings and bindings should stay strict. `[proposal]`

**Related Files**: 10-agent-ready-local-access.md, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/grants.rs, crates/oxidevault-access/src/history.rs, crates/oxidevault-cli/src/main.rs, docs/security/threat-model.md
**Participants**: @rixrix

### ARL-D014 - Phase 1 third wave and the full project check

`status:active` `2026-12-13T15:35:43.000Z` `[phase-1, evidence, gate-g1]`

**Context**: Three implementers closed the review findings of `ARL-D013`, completed the negative tests of task 1.5 and rewrote the attended script of task 1.6. The coordinator then ran the full project check.

**Summary**: The full project check passes on the Phase 1 tree. Fifteen of the seventeen Phase 1 criteria are ticked on observed behaviour. The two that remain need a person: a real user switch, and the attended script run against the bundle.

**Progress**:

- [x] Review finding 2: a save or an upgrade during idle suspension ends no approval and releases nothing until a comparison has succeeded.
- [x] Review finding 3: one table test sends the six version 4 operations and a one-field fill in three states and shows no side effect.
- [x] Review finding 6: the association-order test now tests order, and twelve tests cover the items that had none.
- [x] Review finding 7: the threat model states version 4, the clock, entry change, the user-switch check and the forward-only journal.
- [x] Task 1.5: the four partial negative tests are complete, with two tests that pin the symbolic-link behaviour.
- [x] Task 1.6: script and walkthrough rewritten. Not run against the bundle.
- [ ] Attended: a real user switch, a real sleep past an approval's end, and `attended.sh cli`, `chromium` and `firefox`.

**Decisions**:

| Subject | Decision | Why |
| --- | --- | --- |
| Request during a save in idle suspension | Refused as suspended, where the brief to the implementer allowed serving the held copy. | The save may be writing an edit that the approval has not been compared with. |
| A folder reached through a symbolic link | The same project as the directory it names. It is served under the approval and recorded under the real path. | The desktop resolves the folder itself, so identity is the real directory. A link to a different directory with an identical template is answered as an unregistered folder. |
| Clock failure reason | `[DES-ERR]` now names the stored reason, `lifetime`. | The design said `expired`, which is not a stored value. |
| Task 1.1 wording | The second criterion now refers to `[NFR-2]`. | Since version 2.3, both versions are named only when the desktop is at version 4 or later. |

**Notes**:

- **[ARL-D014.N1]** **[2026-12-13T15:35:43.000Z]** Evidence run by the coordinator on macOS arm64: `scripts/check.rs` exited 0. Its 21 stages cover the format check, shell syntax and `shellcheck` on the scripts it lists, the Markdown lint on 41 files, clippy on the workspace with all targets and warnings denied, the extension's type check, production builds and repeat-build comparison, and the workspace tests. The Rust tests report 714 passed, 0 failed and 8 ignored. `many_projects` passed 8 of 8 in that run and in a single-threaded run; its 5 failures in `ARL-D013.N2` were waits on a loaded machine. `[evidence]`
- **[ARL-D014.N2]** **[2026-12-13T15:35:43.000Z]** Evidence that the new tests guard their change, reported by the implementer: with the idle-suspension fix removed both of its tests fail; with the refusal during a save disabled a held value is released and the test fails; the exact-expiry test fails with the comparison loosened by one; the one-field fill test fails with its check disabled; the replaced-folder test fails with the scope recheck disabled. The two symbolic-link pinning tests were not mutation-checked. `[evidence]`
- **[ARL-D014.N3]** **[2026-12-13T15:35:43.000Z]** The earlier script could not complete in any mode because its working folder made the desktop's socket path longer than the platform allows. The script now uses a short path and refuses a long one. This was found by reading the script and the code. The Sprint 09 journal does not record it. `[finding]`
- **[ARL-D014.N4]** **[2026-12-13T15:35:43.000Z]** Not verified: the attended items above; the Intel macOS lint; Linux and Windows builds, which only the hosted checks cover; the extension smoke tests in real browsers. The `client_limited` and `cooling_down` codes, and so exit status 7, cannot occur until Phase 5 adds the limits. `[limits]`
- **[ARL-D014.N5]** **[2026-12-13T15:35:43.000Z]** One implementer ran the formatter over the whole workspace while another was editing. The format check passes and the lock file is unchanged. Nothing is staged or committed. `[process]`
- **[ARL-D014.N6]** **[2026-12-13T15:35:43.000Z]** Gate G1 is not passed. It needs the attended items and the maintainer's decision on the first pull request. `[gate]`

**Related Files**: 10-agent-ready-local-access.md, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/tests/grant_tests.rs, crates/oxidevault-core/src/revision.rs, fixtures/local-access/attended.sh, fixtures/local-access/README.md, docs/security/threat-model.md
**Participants**: @rixrix

### ARL-D015 - Agent-led acceptance attempt for Phase 1

`status:blocked` `2026-12-13T20:08:28.000Z` `[phase-1, acceptance, evidence]`

**Context**: The maintainer asked whether the agent-led acceptance run had been done before any commit. It had not: it is task group 8.3, at the end of the sprint. A run scoped to Phase 1 was started with an independent agent that wrote none of the code and worked from the walkthrough and the attended script.

**Summary**: The Phase 1 behaviour was not tested through the desktop. The agent built the bundle and reached the first gate, then could not act in the desktop window. No card was answered, so no step after the unlock was reached. No product defect was found, and none could have been found on the paths that ran.

**Progress**:

- [x] `attended.sh help` and `check` run. `prepare` built the bundle and exited 0.
- [x] The app started from the bundle and showed its unlock screen. The `cli` script waited at its first gate.
- [x] Without the desktop: `check --offline` listed the three aliases as not checked and exited 0; `status`, `projects` and `run` each reported that the desktop was not accepting requests and exited 3.
- [ ] Every step that needs a card: blocked.
- [ ] Browser modes: not run. The check reported the browser driver and a Chromium-family browser as missing, and the run was told to install nothing.
- [ ] Real user switch and real sleep: not run, as instructed.

**Notes**:

- **[ARL-D015.N1]** **[2026-12-13T20:08:28.000Z]** The block: access to the development build's window was granted, and then every action in it failed. Three were reported as interrupted, and the fourth, a click on the unlock field, was refused by the session's automatic permission check. The agent made no further attempt, and nothing was typed or clicked in the window. The coordinator did not perform the refused actions in its place. `[blocked]`
- **[ARL-D015.N2]** **[2026-12-13T20:08:28.000Z]** Walkthrough defects found: the walkthrough says to start with `check`, which exits 1 before `prepare` because the bundle does not exist yet; it names a different working folder from the one the script creates and does not say which to use; the script's `cli` mode orders and words some steps differently from Parts 4 to 9. The third is unconfirmed, because the steps were not walked. `[finding]`
- **[ARL-D015.N3]** **[2026-12-13T20:08:28.000Z]** Leak scan, limited: no secret was ever bound, so only the unlock password of the synthetic vault could be searched for. It appears in no captured output and in no file of the throwaway folder. The app's log was empty. The scan of delivered values is not done. `[evidence]`
- **[ARL-D015.N4]** **[2026-12-13T20:08:28.000Z]** Cleanup: the agent ended the app and its driver and ran `attended.sh clean`. The coordinator ended one leftover test driver process that the task 1.6 implementer had started from a scratch copy. The checkout is unchanged, apart from build output under `target/`. `[process]`
- **[ARL-D015.N5]** **[2026-12-13T20:08:28.000Z]** Consequence for the design of task 8.3: an agent can play the person at the desktop only when the session lets it act in the development build's window. Without that, the run reduces to the paths that need no card, and the attended run by the maintainer is the only end-to-end evidence. `[limits]`

**Related Files**: fixtures/local-access/attended.sh, fixtures/local-access/README.md
**Participants**: @rixrix

### ARL-D016 - Agent-led acceptance run for Phase 1, CLI walkthrough through the desktop

`status:done` `2026-12-13T20:50:41.000Z` `[phase-1, acceptance, evidence]`

**Context**: The attempt in ARL-D015 was blocked before the first card. The maintainer asked the coordinator to drive the desktop itself. The maintainer typed the synthetic vault's password at each unlock, because the desktop control tool refuses to act in a password field. The coordinator did everything else through the real window of the development build, with the walkthrough running in a terminal it controlled.

**Summary**: `attended.sh cli` completed against the bundle. All 43 automatic checks passed and none failed. Each Phase 1 behaviour that a person can observe in this mode was observed through the desktop. The run found one script defect, which is fixed, and no product defect in the security behaviour. It did not cover the browser modes, a real user switch or a real sleep.

**Progress**:

- [x] Pairing: the same six-digit code in the terminal and on the card; `status` before pairing exits 3 with `unpaired`.
- [x] Setup: the project is added from its card, three aliases are bound, and `setup`, `status`, `status --json`, `check --offline` and `projects` exit 0.
- [x] Allow once delivers and exits 0. Deny exits 4. A planted `HOME` does not reach the child.
- [x] A 15 minute approval covers uses 1, 2 and 3 with no card. A different argument asks again.
- [x] Entry change: after the covered entry moved to another group, the same command asked again. Activity shows the approval ended with `entry_changed`, and no approval stayed active.
- [x] Pause: `suspended`, exit 3, no card. Resume restores requests.
- [x] A 4 hour approval kept after lock served its command while locked. A different command got `locked`, exit 3. After Stop all on the lock screen the command got "not accepting requests", exit 3. After the unlock the desktop listed what ran while locked.
- [x] Not now: `declined` with a wait of 30 s, exit 4. A request during the wait got the same answer with no card. After the wait the card showed again.
- [x] Quit: a 15 minute approval did not survive a quit and restart. The command asked again, and Activity shows `quit`.
- [x] Revoke: `status` reports the terminal as not paired, `unpaired`, exit 3.
- [x] Leak scan: no bound value, protected field or unlock password of the synthetic vault in the walkthrough output, the working folder, the app log or the shell history. 19 files searched, 0 hits.
- [ ] Browser modes: not run. The browser driver and a Chromium-family browser are not installed, and nothing was installed for the run.
- [ ] Real user switch and real sleep: not run. They need a person.

**Notes**:

- **[ARL-D016.N1]** **[2026-12-13T20:50:41.000Z]** Platform: macOS 26.6.1, arm64, the development bundle built by `attended.sh prepare` from the working tree on `26c95b2` plus the uncommitted Phase 1 changes.
- **[ARL-D016.N2]** **[2026-12-13T20:50:41.000Z]** Script defect, fixed: `prepare` created the local access folder readable by other users. The desktop refused to turn local access on and said the folder needs owner-only permissions, which is the correct fail-closed result. `prepare` now restricts the folder. The script merged before this sprint has the same defect.
- **[ARL-D016.N3]** **[2026-12-13T20:50:41.000Z]** Walkthrough gap, fixed in the script: locking after the entry move asks whether to save. The gate now says to choose Save and lock. The walkthrough defects in ARL-D015.N2 are still open.
- **[ARL-D016.N4]** **[2026-12-13T20:50:41.000Z]** Three steps needed more than background control. Moving an entry exists only in the entry's context menu, so that step used full-screen control for one right-click and gave it back. The password field was typed by the maintainer three times. No flag, setting or request let the terminal approve its own request, and none was looked for beyond the product's visible controls.
- **[ARL-D016.N5]** **[2026-12-13T20:50:41.000Z]** Operator errors, not product defects: one confirm click landed on empty space because the confirm button had moved after a duration was chosen, and one click used a stale element number and pressed Pair browser, which opened a two minute pairing wait that ended with the quit.
- **[ARL-D016.N6]** **[2026-12-13T20:50:41.000Z]** A concern raised during the run is withdrawn: the approval's end was recorded when the next request arrived, five seconds before that request was denied, which is the designed compare-before-release. The card's countdown matched the elapsed time. No timer stall was observed.
- **[ARL-D016.N7]** **[2026-12-13T20:50:41.000Z]** Open question for Phase 2: between the entry change and the next request, the screen may still list an approval that will not be honoured. This was not observed either way.
- **[ARL-D016.N8]** **[2026-12-13T20:50:41.000Z]** Task 1.6 stays open: it needs the `chromium` and `firefox` modes as well. Gate G1 still needs those, the real user switch and the real sleep. `[gate]`

**Related Files**: fixtures/local-access/attended.sh, fixtures/local-access/README.md
**Participants**: @rixrix

### ARL-D017 - Screen catalog and interface review join the agent-led acceptance run

`status:done` `2026-12-13T20:50:41.000Z` `[acceptance, interface, scope]`

**Context**: During the run in ARL-D016 the maintainer asked for the captured screens to be kept as a catalog, and for agent-led acceptance to judge the interface and the experience, not only the security behaviour.

**Summary**: The brief is at version 2.5. `[NFR-8]`, its acceptance criterion, the acceptance entry in `[DES-TEST]` and task group 8.3 now require a screen catalog and an interface and experience review of each surface. The approvals stay as they were, because the maintainer asked for the change. The screens captured in ARL-D016 are kept outside the repository as the first catalog.

**Decisions**:

- The catalog is captured from a scratch project on a neutral path, so that no image shows a user name or a local path. The first catalog does not meet this: its images show the path of the working tree, so none of them is publishable as it is.
- A defect that stops a person from finishing a scenario fails acceptance. Other interface findings are fixed or filed.

**Notes**:

- **[ARL-D017.N1]** **[2026-12-13T20:50:41.000Z]** Findings from the first catalog, desktop, most serious first. (1) On a request card, choosing a duration puts the confirm button at the bottom edge of the window, below a notice, while Allow once stays the highlighted button and a 60 second countdown runs. (2) Notices and the setup guide button appear and disappear above the cards and move every control below them. (3) After the last client is revoked the setup guide opens by itself and pushes the tabs to the bottom edge. (4) Moving an entry has no menu bar or keyboard path. (5) The move dialog says the bindings are kept and does not say that a timed approval covering the entry ends; nothing on screen reports the end afterwards. (6) After an unlock or a restart local access is off and paired terminals are refused, with no prompt to turn it on.
- **[ARL-D017.N2]** **[2026-12-13T20:50:41.000Z]** Wording and consistency. The same thing is called a grant, a timed approval and an approval on one screen and in the CLI. Activity shows protocol identifiers such as `grant_ended` and `entry_changed` as filter and row text, with times in UTC. The desktop shows absolute project paths that wrap in the middle of a name, where the CLI shortens them. Buttons use three full stops where the menu uses an ellipsis. The accent colour of the main button is close to the colour of destructive buttons, most visibly on the Discard and lock and Save and lock pair.
- **[ARL-D017.N3]** **[2026-12-13T20:50:41.000Z]** Errors and feedback. The refusal to turn local access on names neither the folder nor the fix. A completed move is reported only by one word in the status bar. The CLI's hint after a deliberate denial tells the person to run again and choose Allow once.
- **[ARL-D017.N4]** **[2026-12-13T20:50:41.000Z]** What worked well: the request card's order of facts and its plain statement that the child can read and print the values; the matching pairing code; the lock screen strip that stops approvals without a password; the list of what ran while locked; the cross-link from an entry to the projects that use it; and the CLI's fixed shape of state, next step and exit status.
- **[ARL-D017.N5]** **[2026-12-13T20:50:41.000Z]** Limits: the extension was not captured or reviewed. Most captures are at reduced size. Keyboard reach and the screen reader were not tested. Contrast was judged by eye and not measured.

**Related Files**: 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D018 - Six catalog findings become Phase 2 work

`status:done` `2026-12-13T20:53:29.000Z` `[phase-2, interface, scope]`

**Context**: The maintainer accepted findings 1 to 6 of ARL-D017 for Phase 2.

**Summary**: The brief is at version 2.6. It gains `[FR-32]` with its acceptance criterion, a local access screen paragraph in `[DES-DESKTOP]`, and task group 2.10 with six criteria. The approvals stay as they were, because the maintainer asked for the change.

**Decisions**:

- Controls on a request card must not move while it is shown. A control that moves under the pointer can turn a click meant for Deny into another answer, so this is a safety rule and has a test.
- The confirm button of a timed approval moves beside the duration choices and never takes the default focus, which stays on Deny.
- After each change the app makes to the vault, the desktop compares the revision of every covered entry and ends an approval whose entry changed. The comparison before each release stays the control. The new one keeps the screen truthful.
- The offer to turn local access on is a prompt. The app never turns it on by itself.

**Notes**:

- **[ARL-D018.N1]** **[2026-12-13T20:53:29.000Z]** Correction to ARL-D017.N1 item 6: local access was seen off after Stop all on the lock screen and after a restart. An unlock after a plain lock was not observed, so "after an unlock" is not established.
- **[ARL-D018.N2]** **[2026-12-13T20:53:29.000Z]** Not taken into Phase 2 by this change: the wording, activity and colour findings in ARL-D017.N2 and N3. They stay recorded there.

**Related Files**: 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D019 - Phase 1 closing checks, and the catalog covers all three surfaces

`status:done` `2026-12-13T21:06:56.000Z` `[phase-1, acceptance, interface, evidence]`

**Context**: The maintainer asked to continue, and then asked for the desktop, the CLI and the browser extension to be captured so that the catalog can be reviewed easily. Gate G1 is not passed, so no Phase 2 work was started.

**Summary**: `scripts/check.rs` exited 0 on the Phase 1 tree: 714 tests passed, none failed, 8 ignored, lock file unchanged. The walkthrough defects from ARL-D015.N2 are fixed. The screen catalog, which stays outside the repository, now holds 47 desktop images, 39 popup states in light and dark, and 56 CLI texts on one review page. The brief is at version 2.7, which asks for the same page from the final run.

**Notes**:

- **[ARL-D019.N1]** **[2026-12-13T21:06:56.000Z]** Correction to ARL-D016: the `firefox` mode was not blocked. Firefox 162 is installed and that mode needs nothing else, so it could have run and was missed. The `chromium` mode needs Playwright and `CHROMIUM_EXECUTABLE`. Chrome and Edge are installed, and the check only looked for Chromium. It now lists the browsers it finds. Whether the mode works with either of them is not tested.
- **[ARL-D019.N2]** **[2026-12-13T21:06:56.000Z]** Walkthrough corrections: the order `prepare`, `check`, modes, `clean`; the two working folders; the labels "Add this project?", "Browsers" and `grant_ended`; the answer after Stop all; and the step that holds the restart command.
- **[ARL-D019.N3]** **[2026-12-13T21:06:56.000Z]** Defect found, older than this sprint: the Quit action ends the app without asking about unsaved changes, where locking and switching vaults ask. It was read from the code and not reproduced here. It is handled apart from this pull request.
- **[ARL-D019.N4]** **[2026-12-13T21:06:56.000Z]** The extension images come from the built Chromium popup with a stubbed extension API. They show how each state looks, not that a real fill reaches it. No popup state overflowed its width. The Firefox popup was not captured.
- **[ARL-D019.N5]** **[2026-12-13T21:06:56.000Z]** First reading of the extension: Forget this pairing sits beside Fill this login at equal size, with no confirmation seen in the popup's code; Denied, Expired, Cancelled, Filled and Paired repeat the badge as the heading; Close is drawn as the main action while a request waits or a fill completes.
- **[ARL-D019.N6]** **[2026-12-13T21:06:56.000Z]** The check ran while the walkthrough files were being corrected. Those files were linted again on their own afterwards. The full check is to be run once more before a commit.

**Related Files**: 10-agent-ready-local-access.md, fixtures/local-access/attended.sh, fixtures/local-access/README.md
**Participants**: @rixrix

### ARL-D020 - Agent-led acceptance run for Phase 1, Firefox

`status:done` `2026-12-14T04:31:45.000Z` `[phase-1, acceptance, extension, evidence]`

**Context**: ARL-D019 found that the `firefox` mode could run. The coordinator drove the desktop and compared the pairing codes. The maintainer typed the vault password and the made-up login, and brought the extension tab to the front.

**Summary**: All eleven Firefox scenarios were observed to pass against the bundle and Firefox 162: ten in one run of `attended.sh firefox`, and the eleventh in a short run of the same driver. The run found a defect in the extension that made the fill button unreachable after a pairing or a fill. It is fixed with tests and the scenarios were run again on the fixed build.

**Progress**:

- [x] Pair, then Deny: `denied`. Pair, then Allow once: `paired`. The codes matched on both sides each time.
- [x] Fill, then Deny: `denied`, and the fields stayed empty. Fill, then Allow once: `filled`, and the page held exactly the test login.
- [x] Reload, navigate and close while the card waits: `document_changed`, the desktop card closed by itself, nothing was filled.
- [x] No answer: `expired`. Paused: `suspended`. Locked: `unavailable`. Revoked: `unpaired`. No card was shown for the last three.
- [x] Leak scan of 739 files: no vault value and no vault password. The made-up login's password appears only in the instruction that the script prints.
- [ ] The `chromium` mode: not run. It needs Playwright.

**Notes**:

- **[ARL-D020.N1]** **[2026-12-14T04:31:45.000Z]** Defect, also in the merged version, fixed: the extension kept its last outcome until the browser stopped its background, and an open popup keeps the background alive. After a pairing or a fill, the popup offered only Close. The automated tests missed it because they send the fill command directly and never press the popup's button. A popup that opens now sends `open`. An outcome that a popup has already shown then makes way for the ready state. An outcome nobody has seen is still shown, and a request that is running is never hidden.
- **[ARL-D020.N2]** **[2026-12-14T04:31:45.000Z]** Evidence for the fix: the unit tests pass for both builds (45), and the smoke test in Firefox 162 presses the popup's own button after a fill. That smoke test fails with the fix removed. In Chromium the fix is covered by the unit tests only.
- **[ARL-D020.N3]** **[2026-12-14T04:31:45.000Z]** Driver and script defects, fixed: the toolbar step did not return to the login page or open a fresh popup; the Firefox driver had no close and open steps; an interrupted run left a pipe that stopped the next one. `prepare` was confirmed: local access turned on at the first try.
- **[ARL-D020.N4]** **[2026-12-14T04:31:45.000Z]** Three earlier attempts were stopped and are not counted: a pairing code expired unanswered, the vault locked itself during setup, and the defect in N1. The coordinator also started one pairing before checking that its own click had worked.
- **[ARL-D020.N5]** **[2026-12-14T04:31:45.000Z]** Security finding, not fixed: an unsaved draft kept the vault unlocked for nearly seven hours. The status bar says so and this is the intended behaviour, but a forgotten draft turns the idle lock off without a limit. It needs a decision. `[decision-needed]`
- **[ARL-D020.N6]** **[2026-12-14T04:31:45.000Z]** Desktop defect, not fixed: after a new entry is saved, nothing holds the keyboard focus, and the menu commands stay disabled until something is clicked. It belongs to the keyboard work of Phase 2.
- **[ARL-D020.N7]** **[2026-12-14T04:31:45.000Z]** Interface findings, not fixed: the pairing card says Allow once for a pairing that lasts; "No browser found. Install one" is shown for an installed browser that was never opened; registering a browser moves the rows under the pointer; each Firefox restart leaves a paired client that can no longer connect; a locked vault reads as Not connected in the popup, because the endpoint is closed.
- **[ARL-D020.N8]** **[2026-12-14T04:31:45.000Z]** Finding 6 of ARL-D017 is now confirmed for a plain lock and an idle lock: local access is off after each unlock. This closes the correction in ARL-D018.N1.
- **[ARL-D020.N9]** **[2026-12-14T04:35:35.000Z]** `scripts/check.rs` exited 0 on the tree with the fix: 714 Rust tests and 45 extension tests passed, none failed, lock file unchanged. Only this journal and the walkthrough changed afterwards, and both were linted.

**Related Files**: extensions/browser/entrypoints/background.ts, extensions/browser/entrypoints/popup/main.ts, extensions/browser/tests/extension.test.mjs, extensions/browser/tests/firefox-smoke.mjs, extensions/browser/tests/firefox-steps.mjs, fixtures/local-access/attended.sh, fixtures/local-access/README.md
**Participants**: @rixrix

### ARL-D021 - Plan for the findings of the Firefox run

`status:done` `2026-12-14T04:38:44.000Z` `[phase-2, phase-3, security, interface, plan]`

**Context**: The maintainer asked for a plan for the open findings of ARL-D020, not only a list.

**Summary**: Each finding was traced to its cause and has requirements, design and test criteria in version 2.8 of the brief: `[FR-33]` and `[FR-34]`, additions to groups 2.2, 2.10 and 3.2, and the new group 2.11. One needs a decision first, Open Question 19, because it replaces an accepted decision record.

**Causes**:

- **Idle lock.** `check_idle` in `app.rs` shows a footer warning and returns when there are unsaved changes. This is the policy of `ADR-0001`. Local access is suspended at that point, but the window stays readable.
- **Menus after a save.** The editor's close event drops the focused field and nothing takes the focus. The menu actions are registered on the shell, so without a focused element inside it they are disabled. The toolkit has a lost-focus listener that the app does not use.
- **Allow once on a pairing.** One card builder serves pairing, run and fill requests and has one fixed label.
- **No browser found.** Detection looks only for the browser's profile folder, which does not exist until its first start.
- **Dead Firefox clients.** The Firefox build keeps its credential in session memory on purpose, so it ends with the browser. The desktop is not told, and the list does not say which browser a client is.

**Decisions**:

- The cover is proposed over an encrypted draft on disk, because it adds no secret file and needs no recovery path. Its limit is that the decrypted vault stays in memory, as today.
- The Firefox credential is not kept longer to avoid dead clients. That would weaken a deliberate protection.
- No protocol change: the browser label uses a field that version 4 already has, so this does not hold up the protocol freeze at gate G1.
- Order in Phase 2: 2.11 first, because it is the security item, then the focus fix in 2.2, then 2.10.

**Notes**:

- **[ARL-D021.N1]** **[2026-12-14T04:38:44.000Z]** Feasibility was checked by reading the code and the pinned toolkit's source. Nothing was built or prototyped.
- **[ARL-D021.N2]** **[2026-12-14T04:38:44.000Z]** Group 2.11 touches `app.rs` and the quit rules, so the separate fix for quitting with unsaved changes should be merged before it starts.

**Related Files**: 10-agent-ready-local-access.md, docs/adr/ADR-0001-idle-lock-with-unsaved-edits.md
**Participants**: @rixrix

### ARL-D022 - An idle vault with unsaved changes is hidden

`status:done` `2026-12-14T04:44:09.000Z` `[phase-2, security, decision]`

**Context**: Open Question 19 asked whether the idle time should hide the vault even when there are unsaved changes.

**Summary**: The maintainer decided yes. After the idle time the window is covered and asks for the master password again. The draft stays in memory. This replaces the policy of `ADR-0001`. Task group 2.11 writes the new decision record and builds it, first in Phase 2.

**Related Files**: 10-agent-ready-local-access.md, docs/adr/ADR-0001-idle-lock-with-unsaved-edits.md
**Participants**: @rixrix

### ARL-D023 - Sleep and user switch observed, and a review of the popup fix

`status:done` `2026-12-14T06:57:49.000Z` `[phase-1, acceptance, security, evidence]`

**Context**: Gate G1 needed a real sleep and a real user switch, which only a person can do. The popup fix of ARL-D020 had been written after the independent review.

**Summary**: Both checks gave the expected result on macOS 26.6.1 on Apple silicon. The maintainer put the Mac to sleep and switched the session. The coordinator set up the approvals and a script that tried the command by itself. The sleep check also showed that the idle lock does not count sleep. A second reviewer read the popup fix, and its one real point is fixed.

**Progress**:

- [x] Sleep: a 5 minute approval that also works while locked, made at 17:59:32. The system log shows the Mac asleep from 18:03:17 to 18:06:31, across the end at 18:04:32. The approval was recorded as ended with `lifetime` at 18:06:31, and the command was not covered at 18:11:32.
- [x] User switch: a 15 minute approval. After a switch to the login window the command was refused four seconds later and again after the return, exit 3 both times. Activity shows `logout` in the same second as the switch. The window said that another user took over the computer.
- [x] A locked screen alone ended nothing, as expected.
- [x] Leak scan of the run: no hits.
- [ ] A switch into the second account's own desktop: not observed. The login window was used.

**Notes**:

- **[ARL-D023.N1]** **[2026-12-14T06:57:49.000Z]** Security finding, older than this sprint: the idle timer uses a clock that stops during sleep. In the sleep check the vault locked 13 minutes after the last input instead of 5. A vault left open when the lid closes is open at the wake. The fix joins group 2.11 and `[FR-33]`, and the threat model states the limit until then.
- **[ARL-D023.N2]** **[2026-12-14T06:57:49.000Z]** A request that was waiting when the Mac went back to sleep ended with a transport error, exit 5, and nothing was released. The message does not tell the person what happened.
- **[ARL-D023.N3]** **[2026-12-14T06:57:49.000Z]** Review of the popup fix: no way was found to hide a running request or a pairing code, and nothing new can send an operation. One weakness was found: an outcome counted as shown when it was answered, so a warning could be lost if the popup closed before it drew. The popup now says what it has drawn, and only that counts. The new test fails for each of three ways of breaking the rule. The Firefox smoke test passed three times.
- **[ARL-D023.N4]** **[2026-12-14T06:57:49.000Z]** `scripts/check.rs` exited 0 with that change: 714 Rust tests and 45 extension tests passed. Only documents changed afterwards.
- **[ARL-D023.N5]** **[2026-12-14T06:57:49.000Z]** The attended criterion of task 1.3 is left for the maintainer to mark. Task 1.6 needs the `chromium` mode. `[gate]`

**Related Files**: docs/security/threat-model.md, fixtures/local-access/README.md, extensions/browser/entrypoints/background.ts, extensions/browser/entrypoints/popup/main.ts, 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D024 - Phase 2 started on a stacked pull request

`status:done` `2026-12-14T09:23:19.000Z` `[phase-2, scope, decision]`

**Context**: The first pull request was open with its hosted checks running. The maintainer asked to start Phase 2 at once and allowed stacked pull requests. Gate G1 is otherwise unchanged: the first pull request still needs the `chromium` attended run before it is merged.

**Summary**: Phase 2 is built on `feat/sprint-10-desktop`, stacked on the first pull request. Groups 2.1, 2.2, 2.4, 2.5, 2.7, 2.9 and 2.11 are built, and most of 2.10. Groups 2.3, 2.6 and 2.8 and the rest of 2.10 follow in a third pull request, so that this one stays readable.

**Decisions**:

- The fix that asks before quitting with unsaved changes is the first commit of the stack, as the maintainer decided. It was reviewed by the coordinator first.
- The palette searches the whole vault and not only what the list shows, as `[FR-12]` asks. A new entry starts with the cursor in its title.
- The cover offers **Stop all** for approvals that keep working, as the lock screen does.
- The window has a minimum size of 960 by 720, so that an approval card and its confirm button always fit.
- The worktree and branch row gives up after 80 ms and then shows nothing, so that it never moves a button after the card is drawn.

**Related Files**: 10-agent-ready-local-access.md, crates/oxidevault-app/src/palette.rs, crates/oxidevault-app/src/cover.rs, crates/oxidevault-app/src/generator_ui.rs, crates/oxidevault-app/src/access/checkout.rs
**Participants**: @rixrix

### ARL-D025 - Review of the idle cover

`status:done` `2026-12-14T09:23:19.000Z` `[phase-2, security, review, evidence]`

**Context**: Group 2.11 needs an independent review before it is integrated. A reviewer who did not write the code read the change and looked for ways to see, copy, change or release vault content while the vault is hidden.

**Summary**: No critical or high finding, and no way was found to see, copy or save a vault field while the vault is covered. Eleven smaller points were confirmed. Nine are fixed with tests and two are stated as limits.

**Progress**:

- [x] Fixed: a file picker opened before the cover could change the hidden draft; an approval not marked to keep working could survive the idle time after a save; the cover offered the key file of a vault that has no password, which was the whole key; a typed password could stay in the field; a key file was read without a limit; some typing did not count as activity; the threat model contradicted the code; a dialog could stay above the unlock screen.
- [x] Found by the coordinator when the parts were joined: the three new menu actions were not held back at the idle time. They are now, and a test walks the whole action table, so that a new action cannot be forgotten.
- [x] Limits stated in `ADR-0002` and the threat model: quitting from the Dock, a logout and a shutdown end the app without a question; a system file panel that is already open stays on screen.
- [x] Mutation checks: 22 of 22 changes to the fixed code made a test fail.
- [ ] An attended sleep with the new idle clock. The test platform sends no wake report.

**Notes**:

- **[ARL-D025.N1]** **[2026-12-14T09:23:19.000Z]** The decrypted vault stays in memory while it is covered. Only a lock removes it.
- **[ARL-D025.N2]** **[2026-12-14T09:23:19.000Z]** Local access tests that run many clients failed at times while three builds shared the machine. The same tests failed in two checkouts without a common change, and passed one at a time.

**Related Files**: docs/adr/ADR-0002-cover-an-idle-vault-with-unsaved-changes.md, docs/security/threat-model.md, crates/oxidevault-app/src/cover.rs, crates/oxidevault-app/tests/cover_ui.rs
**Participants**: @rixrix

### ARL-D026 - Phase 2 tried in the real app

`status:done` `2026-12-14T09:47:52.000Z` `[phase-2, acceptance, interface, evidence]`

**Context**: The parts of Phase 2 were joined and the full check had passed. The coordinator then used the development bundle through its real window, with the synthetic vault. The maintainer typed the master password twice.

**Summary**: Every built part that a person can reach was used and behaved as designed. Five flaws in how things look were found, four of them fixed with tests where a test can see them.

**Progress**:

- [x] Command-K finds an entry and a command, Enter opens the entry, and the generator opens from it.
- [x] The arrow keys move the selection from the search field. A new entry has the cursor in its title. File and Entry menu commands work right after a save.
- [x] A pane was dragged wider and the width was in the preferences file afterwards.
- [x] Pairing card with **Pair**, its lifetime and **Deny** focused. The confirm button of a timed approval beside the durations.
- [x] Idle vault: with a draft open, the vault was hidden after five minutes. The approval marked to keep working was served, and another command got `suspended`. **Stop all** ended it without a password. Command-K, Command-N and Command-F did nothing. Quit offered to keep or discard the changes. The master password brought the same draft back.
- [x] Quit with unsaved changes asked first.
- [x] Leak scan of the run: 19 files, no hits.
- [ ] A real sleep with the new idle clock.

**Notes**:

- **[ARL-D026.N1]** **[2026-12-14T09:47:52.000Z]** Fixed: the password field shrank to a few pixels in a narrow detail pane; wide side panes pushed the detail out of a smaller window; table headings were too faint in dark mode, because the tables kept the toolkit's own colours; the palette had no search icon. The table colours joined the contrast test.
- **[ARL-D026.N2]** **[2026-12-14T09:47:52.000Z]** Not fixed: with the confirm button beside the durations, **Keep working after the vault locks** sits at the lower edge of a window of the default height and is easy to miss. It belongs to the rest of group 2.10.

**Related Files**: crates/oxidevault-app/src/shell.rs, crates/oxidevault-app/src/entry_editor.rs, crates/oxidevault-app/src/theme.rs, crates/oxidevault-app/src/icons.rs, crates/oxidevault-app/tests/desktop_ui.rs
**Participants**: @rixrix

### ARL-D027 - Agent-led acceptance run for Phase 1, Chromium

`status:done` `2026-12-14T10:28:22.000Z` `[phase-1, acceptance, evidence]`

**Context**: `attended.sh chromium` was the last attended mode of task 1.6 without a run, and the popup fix of ARL-D020 was covered on Chromium by unit tests only. Entries ARL-D024 to ARL-D026 belong to the Phase 2 branch.

**Summary**: All eleven scenarios passed in one run, on macOS 26.6.1 on Apple silicon with Chrome for Testing 156.0.8078.4 and the bundle of the Phase 1 code. The script reported no failed check. An agent operated the desktop, and the maintainer typed the passwords and unlocked the vault.

**Progress**:

- [x] Pairing: the six digits were the same in the browser and on the desktop, both times. Deny gave `denied`, and Allow once gave `paired`.
- [x] The popup offered the next fill after a pairing, a denial and a fill, without waiting for the browser to stop the background.
- [x] Fill: Deny left the form empty. Allow once filled both fields.
- [x] Reload, navigation and closing the page while the card waited each gave `document_changed`, and no card stayed on the desktop.
- [x] An unanswered card expired. A paused desktop gave `suspended`, a locked vault gave `unavailable`, and a revoked browser gave `unpaired`. Local access stayed off after the unlock until it was enabled again.
- [x] Leak scan of the throwaway folder and the logs, 214 files: the typed passwords were not found, with a control that had to be found. The scan does not see inside compressed or encrypted browser storage.

**Notes**:

- **[ARL-D027.N1]** **[2026-12-14T10:28:22.000Z]** The Chromium driver now brings the login page to the front before each toolbar action. The walkthrough asks a person to open the extension tab for the digits, and the toolbar action has to belong to the login page. The extension itself did not change.
- **[ARL-D027.N2]** **[2026-12-14T10:28:22.000Z]** Screen finding: after the last browser is revoked, the setup guide returns to **Pair the browser** while **Try it** still says **Done**. It joins the Local access fixes of group 2.10.
- **[ARL-D027.N3]** **[2026-12-14T10:28:22.000Z]** `scripts/check.rs` exited 0 with that driver change: 714 Rust tests and 45 extension tests passed, none failed. Only this journal changed afterwards.
- **[ARL-D027.N4]** **[2026-12-14T10:28:22.000Z]** Every mode of task 1.6 has now completed. That criterion and the attended one of task 1.3 are left for the maintainer to mark. `[gate]`

**Related Files**: extensions/browser/tests/desktop-steps.mjs, fixtures/local-access/attended.sh, 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D028 - The maintainer accepted the attended criteria of Phase 1

`status:done` `2026-12-14T10:43:33.000Z` `[phase-1, acceptance, decision]`

**Context**: Only the maintainer marks an attended criterion. ARL-D023 and ARL-D027 left two open: the user switch of task 1.3 and the three attended modes of task 1.6.

**Summary**: The maintainer accepted both and asked for the first pull request to be marked ready for review. The limit of ARL-D023 stays: the switch was made to the login window and not into a second account's own desktop.

**Related Files**: 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D029 - A real sleep hides or locks an idle vault

`status:done` `2026-12-14T11:19:35.000Z` `[phase-2, acceptance, security, evidence]`

**Context**: Task 2.11 asks for an attended sleep. The idle clock that counts sleep had only been tested with a simulated clock.

**Summary**: Both cases gave the expected result on macOS 26.6.1 on Apple silicon with the default idle time of five minutes. The maintainer put the Mac to sleep, woke it and typed the password. An agent operated the rest, with a synthetic vault and the bundle of this branch.

**Progress**:

- [x] With an unsaved new entry: last input 23:55:32, sleep 23:56:31, full wake 00:08:04. The Mac was awake for less than three of those minutes. The window was covered and showed no vault content. After the master password the draft was back with its title and user name. The vault file was byte-identical.
- [x] With nothing unsaved: last input 00:08:52, sleep 00:09:23, full wake 00:19:04. The Mac was awake for less than two of those minutes. The vault was locked, with **Locked after inactivity**.
- [x] Leak scan of the run: no hits.

**Notes**:

- **[ARL-D029.N1]** **[2026-12-14T11:19:35.000Z]** The time awake was below the idle time in both cases, so only the counted sleep can have ended them. Before this change the vault stayed open in the same case (ARL-D023.N1).
- **[ARL-D029.N2]** **[2026-12-14T11:19:35.000Z]** Limit: macOS woke for a short maintenance period during each sleep, after the idle time had passed, and the app may have hidden or locked the vault then. The first frame after a full wake without such a period was not recorded.

**Related Files**: docs/security/threat-model.md, 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D030 - The maintainer accepted the sleep check of task 2.11

`status:done` `2026-12-14T11:20:33.000Z` `[phase-2, acceptance, decision]`

**Context**: Only the maintainer marks an attended criterion. ARL-D029 recorded the result.

**Summary**: The maintainer accepted the sleep check, with the limit in ARL-D029.N2. Every criterion of task 2.11 is now met.

**Related Files**: 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D031 - First pull request merged, and the rest of the desktop work planned

`status:done` `2026-12-14T11:30:59.000Z` `[phase-2, scope, docs]`

**Context**: The maintainer merged #10 and asked for the documents and their references to be brought up to date. #11 is ready for review with its hosted checks running.

**Summary**: The third pull request finishes the desktop part of Phase 2: groups 2.3, 2.6 and 2.8, and the open criteria of 2.10. The README, the blueprint and the gate table now match what is merged and what is in review. The maintainer asked for these edits to go into #11.

**Notes**:

- **[ARL-D031.N1]** **[2026-12-14T11:30:59.000Z]** Group 2.3 comes first. Notices on the local access screen and the stated consequence in group 2.10 use its notification component.
- **[ARL-D031.N2]** **[2026-12-14T11:30:59.000Z]** Open Question 18 had to be decided before group 2.8. It is decided in ARL-D032.
- **[ARL-D031.N3]** **[2026-12-14T11:30:59.000Z]** One part of client upkeep in group 2.10, the browser's own label, needs the extension change of task 3.2 and stays open until Phase 3.

**Related Files**: README.md, docs/specs/00-blueprint/blueprint.md, 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D032 - Accessible names without a new dependency

`status:done` `2026-12-14T11:33:35.000Z` `[phase-2, accessibility, decision]`

**Context**: Open Question 18 asked how to prove that no control lacks an accessible name. A test that lists the accessibility nodes needs the toolkit's base crate and adds four lock-file entries.

**Summary**: The maintainer chose no new dependency. The icon-button helper takes a required name, so an icon button made with it cannot be built without one. The attended screen-reader pass covers the rest.

**Notes**:

- **[ARL-D032.N1]** **[2026-12-14T11:33:35.000Z]** Limit: a control made without the helper is found only by the test of group 2.8 that lists icon-only controls, by review or by the screen-reader pass.

**Related Files**: 10-agent-ready-local-access.md
**Participants**: @rixrix

### ARL-D033 - Desktop polish and verification

**Scope.** Groups 2.3, 2.10, 2.6 and 2.8 on `feat/sprint-10-desktop-polish`, based on pull request #11 at `23944f7`. The browser extension and terminal work remain in Phases 3 and 4.

- Copying through the entry detail, keyboard, command palette and generator shares the existing clipboard deadline. The notice shows the field and, when present, its entry title. **Clear now** checks the current clipboard before clearing it. Lock and cover remove the app's notification layers immediately, including during an exit animation. Save and import results, and command errors, use in-app notices.
- Local Access results use the same notification component without changing request card layout. A revoked browser's guide shows later steps as pending. The keep-after-lock choice is closer to the duration controls. The desktop compares affected timed approvals immediately after an entry change and shows the reason for an end. The vault view offers to turn Local Access back on if a pair exists. Reading the hint opens no listener and writes no policy.
- One Preferences screen holds appearance, the existing timers, auto-save and backup. The new appearance key defaults to System and a forced theme survives a system appearance change. The existing preference keys are preserved.
- Icon-only button helpers require accessible names. Status and notification messages use live regions without announcing each countdown tick.

**Evidence and limits.** Headless tests on Apple silicon macOS 26.6.1 use synthetic vaults and profiles. The initial clipboard test failed because **Clear now** was missing, and the browser guide test failed because **Try it** was still marked Done after revocation. App-wide verification of icon-only names, focus traversal on every screen, and the live screen-reader pass remain open. The client browser name still depends on task 3.2. No attended criterion was marked.

**Checks.** The workspace check passed formatting, linting, API documentation, and the 45 extension tests. The test of the Local Access offer passed after changing it to try connecting to the socket; the directory is expected to persist after shutdown. The app suites passed across split runs, including all eight multi-client cases in the serial rerun after three timed out in the earlier run. The remaining workspace crates also passed their tests in a separate run. No dependencies changed.

### ARL-D035 - Keyboard focus and accessible names

The vault dialogs, command palette, password generator and Local Access removal confirmation keep keyboard focus within the open layer. Removal starts on **Cancel**. Escape cancels without revoking a client.

On Apple silicon, the desktop tests reproduced focus leaving the change-key dialog, palette and removal confirmation. The corrected tests pass with synthetic fixtures. The icon-button test covers 16 kinds of control, including controls inside the editor and history. It checks the labels passed to the toolkit. It cannot find controls built outside the shared helper.

The final removal change has headless coverage. A native recheck, the complete reading order and the attended screen-reader pass remain open.

### ARL-D036 - Browser gestures and single-field approvals

The popup subscribes to the background and reports an outcome as seen after drawing it. The fill command and context menu carry the original tab into the same fill path. The popup uses the tab and origin it displayed. A later active-tab lookup can cancel the request, never redirect it. The only new permission is `contextMenus`. A shortcut or menu result survives a background restart as one state word in session storage.

The desktop card names the requested fields. The approved set belongs to the single-use ticket and determines what the desktop returns. The extension checks for the exact set before writing. For a login without a form, the action is the bare canonical HTTPS origin. A serialized form action always has a path. The card explains that scripts on the page handle the login.

On Apple silicon, the two built extensions passed 73 tests. A temporary Chromium 156 profile exercised first install, options, popup states and Enter. A temporary Firefox 162 profile exercised its registered command through the browser key element. Both smoke tests used a synthetic helper. The separate desktop-window integration exercised all three new login shapes in Chromium through the compiled helper. The broker test verified the card, exact answer, replay refusal and browser label. The Chromium and Firefox leak checks passed for approval, denial and navigation with synthetic markers.

The independent agent source review identified a missed one-time-code refusal, a popup tab race and an incompatible browser label check in the native helper. It also flagged unnecessary retention of confirmation text in test instrumentation. The follow-up review found no remaining blocker after correction. It did not cover attended behaviour.

Physical shortcuts in text fields, the Chromium command and real context-menu clicks on both browsers remain open. No attended check was marked.

### ARL-D037 - Read-only terminal view and CLI improvements

On 2026-12-16, Phase 4 added a non-exiting command parser, completion scripts, display-width alignment, shared terminal sanitising and a separate full-screen companion. The launcher resolves its sibling without searching the shell path. Both programs use the same verified local connection and pair credential checks. The app bundle builds, copies and signs the companion with the other helpers.

The desktop answers the authenticated terminal about its own enrollment. A lock or privacy cover returns `locked` without rows, even if a timed approval can continue. Projects are limited to scopes observed for this pair in the current session. Recent launch and workflow records need a binding that still identifies their project. Unresolvable records are omitted. The view hides arguments even when the pending request includes them. Approval and activity rows contain no command, arguments or approval identifier.

Independent security review of task 4.3 found two issues. A poll could consume a clock failure and repeated polls could cause unbounded template reads. The overview now uses the broker’s previous clock sample and enforces a separate minimum interval of 250 ms per pair across connections. The reviewer checked both fixes and reported no remaining blockers. Synthetic tests exercised separate enrollments, a browser refusal, approval projection, clock failure, lock and cover.

On Apple silicon, CLI tests passed with unchanged golden files, non-UTF-8 child arguments and all three completion scripts. A 60-column pseudo-terminal exercised wide characters, empty and nonempty `NO_COLOR`, `CLICOLOR=0` and forced colour. Four 80 by 24 snapshots omit a synthetic argument marker. A redirected view exits 2 without drawing. Losing a response replaces previous rows and a stalled connection expires its display after two seconds.

The lock file adds 29 third-party packages without changing existing versions. The new packages are included in the licence notices. On 2026-12-16 a version-specific [OSV batch lookup](https://google.github.io/osv.dev/post-v1-querybatch/) returned no matching advisories for the 35 queried crate versions, including the eight direct pins and all new packages. This is a point-in-time result. The all-target feature tree for `oxidevault-cli` contains no Ratatui, Crossterm, signal-hook or mio.

A synthetic desktop integration test paired through the desktop, ran the real CLI and its sibling in a pseudo-terminal, observed a pending launch within two seconds and saw the remaining uses after desktop approval. The transcript stayed in memory. A separate disposable terminal check verified normal quit, Ctrl+C, termination, hang-up, suspend and resume, refusal with a dumb terminal and recovery from a synthetic panic. The macOS kernel can set the transient pending-input flag after a mode change. The comparison excluded this flag and checked the remaining terminal settings and alternate-screen exit.

An attended check and release package qualification remain separate. No attended item was signed off.

#### Countdown correction and Part B notes

Two requests entered the queue at the same instant. The desktop showed the first after five seconds. At 19 seconds the second request had 41 seconds left, but the old lookup returned zero and the overview reported one. A read-only lookup now uses the requested row’s own start time. Both regression tests and the unchanged distinct-deadlines test passed. The visible card still uses its original lookup.

These four implementation notes are for Part B only. They do not change the plan or protocol. Paths below are relative to the named crate’s source directory.

- Guard. Keep hook failures separate from normal usage guidance in the CLI (`args.rs:66`, `main.rs:191–203`).
- Doctor. Keep any ancestor hint separate from the CLI’s project selection (`main.rs:308`). The access client can open a connection before authentication (`terminal_client.rs:33–58`).
- Redaction. Parse any masking option before the CLI’s `--` separator (`args.rs:135–146`). Keep masked execution separate from direct `execve` (`run.rs:163`).
- Request card. If approved, carry one masking state through the protocol, desktop plan, request card and timed approval matching (access crate `protocol.rs:254–260`, app `access/mod.rs:142–147,793–797` and `access/grants.rs:166–171`).

#### Packaged terminal checks

On 2026-12-16, the documented macOS symlink failed to start `watch`. The regression test `watch_follows_the_cli_symlink_to_the_bundled_companion` failed before the fix and passed after the CLI resolved its executable before looking for the companion. The rebuilt 0.2.6 development bundle passed `codesign --verify --deep --strict` on Apple silicon. The linked CLI started the bundled view, showed offline retry and restored the terminal on quit. A copy without its companion refused to use a substitute on the search path. Both universal terminal helpers passed signature and architecture checks. Intel execution and the universal release disk image remain unverified.

An agent used the direct bundled CLI with a disposable vault before the symlink fix. One paired terminal showed three ready bindings. All four tabs and help opened. A request counted down, expired after 60 seconds and cleared from the overview. The CLI exited 4 with retry guidance. Activity showed the expiry. Filtering hid the row and Escape restored it. Quit restored the cursor and screen. A filter with no matches left a blank body. The desktop setup tracker suggested trying the command with only one of three bindings ready.

Desktop automation disconnected before the second pairing. The live two-client isolation, denial, approval, timed reuse and lock recovery checks remain open. The disposable profile was removed. No attended criterion was marked.
