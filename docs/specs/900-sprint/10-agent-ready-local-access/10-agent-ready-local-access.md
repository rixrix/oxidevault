---
afx: true
type: SPRINT
status: Approved
owner: "@rixrix"
version: "2.23"
created_at: "2026-12-12T13:19:37.000Z"
updated_at: "2026-12-25T12:12:01.000Z"
tags: ["10-agent-ready-local-access", "sprint"]
approval:
  spec: Approved # Draft | Approved
  design: Approved # gated on spec: Approved
  tasks: Approved # gated on design: Approved
---

# Interfaces and agent-ready local access — Sprint 10

> **Format**: Single-document SDD. Carries spec + design + tasks in one file for fast, surgical feature work.
> **Approval gates**: Sections must be approved in order — Spec → Design → Tasks → Code. Track via the `approval` block in frontmatter.
> **Graduation**: Run `/afx:sprint graduate` to split into `spec.md` / `design.md` / `tasks.md` when scope grows. Section structure below mirrors the parent templates (demoted one heading level) so graduation is a clean extract + heading-level promote + `@see` path retarget.

---

<!-- SPRINT-SECTION-START: SPEC (maps to spec.md on graduation — includes References + Section 1 body; drop `## 1. Spec` wrapper, promote ### → ##) -->

## References

> **Upstream Context**: Link to relevant proposals, research, or architecture docs that drove this sprint.

- **Proposal**: [Sprint 09 brief](../09-browser-and-agent-access/09-browser-and-agent-access.md), revision 1.9. This sprint builds on its protocol, broker, CLI and extension.
- **Research**: An interface audit, a crate review and a security review were carried out for this sprint. Their conclusions are recorded in `[DES-DEC]`, `[DES-DEPS]` and `[DES-SEC]`.
- **Architecture**: `docs/security/threat-model.md`. Its known limits for timed approvals list the items the debt gate closes.
- **Tracking**: [Issue 9](https://github.com/rixrix/oxidevault/issues/9)
- **Journal**: [Sprint journal](journal.md)

---

## 1. Spec

> The WHAT — requirements, acceptance, scope. Mirrors `spec/assets/spec-template.md`. Use `[FR-X]` / `[NFR-X]` anchors so code `@see` links can be retargeted cleanly after graduation.

### Problem Statement

Sprint 09 built local access: a paired terminal or browser asks the unlocked desktop, and the person approves each request. Its review left known gaps. Hands-on use since then showed two more things: the three interfaces work but feel unfinished, and a coding agent does not reach for local access unprompted.

Four problems remain.

1. **Known security debt.** A timed approval can outlive its limit if the wall clock is set back during sleep. Moving or editing a covered entry does not end the approval. Logout is treated as quit. Six negative tests are missing.
2. **The interfaces slow people down.** The desktop has no command palette, a list that answers two keys, fixed panes and a status line that is easy to miss. The extension is a popup that fails on common login shapes. The CLI has a hand-written parser, no completions and no live view.
3. **Agents do not know how to use local access.** Nothing tells a coding agent to run `oxidevault-cli run` in place of asking for a pasted secret. No command explains why a request failed. A linked worktree of a bound repository starts with no bindings.
4. **Secrets still leak around an approved command.** A secret typed into an agent's command can be saved by the coding tool in its own files. A command that prints a bound value hands it to the model. A Git token has no path that keeps it out of the agent's environment. Nothing checks project files or agent state for a bound value.

The sprint is delivered in three parts. A debt gate closes problem 1. Part A, the interface overhaul, answers problem 2. Part B, agent readiness, answers problems 3 and 4. Part A comes first because Part B adds new CLI output and a new request card, and each should be built once on the new structure.

### Delivery order

| Part | Phases | Outcome |
| --- | --- | --- |
| Gate | 0 and 1 | Probes answered, new crates approved, Sprint 09 debt closed, protocol version 4 frozen |
| A. Interface overhaul | 2, 3 and 4 | Desktop, extension and CLI are keyboard-first and guide the person |
| B. Agent readiness | 5, 6 and 7 | An agent finds and uses the approved path, and less can leak around it |
| Close | 8 | Documents, verification, independent review and an attended run |

**Scope split of 2026-12-26.** The maintainer froze the scope of the first Part B pull request at what is built and reviewed, so that it can merge on its own. It holds groups 5.1, 5.2, 6.1 and 6.2 and the skill and instructions of 5.3. The hook entries of 5.3, groups 5.4, 5.5, 6.3 and 6.4 and Phase 7 move to a follow-up sprint, together with the qualification of the second coding tool and the two-worktree scenario of ten runs for each tool. Their requirements, criteria and security limits move word for word and none is waived. They stay readable here, marked as moved, and do not hold back the close of this sprint.

### User Stories

#### Primary Users

- A developer who leaves coding agents running for hours across several projects and worktrees.
- A coding agent that runs shell commands in a project folder on that developer's Mac.
- A person who uses the desktop app and the browser extension every day for ordinary logins.

#### Stories

**As a** developer
**I want** a timed approval to end when its time, its entry or my login session changes
**So that** an approval never covers more than I agreed to

**As a** person at the desktop
**I want** to reach any entry and any command from the keyboard
**So that** copying a login takes two keystrokes and no hunting

**As a** person in the browser
**I want** to start a fill with a shortcut on any common login page
**So that** signing in does not depend on the page's layout

**As a** developer in a terminal
**I want** completions, aligned output and a live view of my requests and approvals
**So that** I can see what my agents are waiting for without opening the desktop

**As a** coding agent
**I want** to learn from the project what it needs and how to ask for it
**So that** I run the approved command path and never ask for a pasted secret

**As a** developer
**I want** a command line that carries a secret to be refused before it runs
**So that** my coding tool never saves that secret in its own files

**As a** developer
**I want** bound values masked in captured output and found in files before I commit
**So that** a mistake does not hand a secret to the model or to a public repository

**As a** developer
**I want** `git push` to ask the desktop for its token
**So that** the token never sits in the agent's environment or in a file

### Requirements

#### Functional Requirements

Debt gate:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-1 | A timed approval ends at its limit measured on a clock that counts system sleep and is unaffected by changes to the wall clock. | Must Have |
| FR-2 | A timed approval ends when an entry it covers is moved to another group, moved to the recycle bin, deleted, or has any field edited. The end is recorded with its reason. | Must Have |
| FR-3 | Logout ends every timed approval and closes local access, as quit does. Fast user switching away from the session does the same within the recheck interval. The app detects it by comparing the owner of the console device with its own user, which needs no `unsafe` code. If the attended check in task 1.3 shows that the detection does not work, user switching is recorded as a stated limit in the threat model. | Must Have |
| FR-4 | After the person chooses **Not now** for a project folder, the CLI reports `declined` for that folder and states how long until it can ask again. It does not report `expired`. | Must Have |
| FR-11 | `fixtures/local-access/attended.sh` runs its `cli`, `chromium` and `firefox` subcommands end to end against the bundled app, and each has been exercised once in that form. | Must Have |

Part A, desktop:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-12 | A command palette opens with one shortcut from anywhere in an unlocked vault. It finds entries by title, user name, URL host, group and tag, and runs every command the menus offer. For a chosen entry it offers copy user name, copy password, copy one-time code, open URL and edit. It shows no field value, and it writes no search text or recent list to disk. | Must Have |
| FR-13 | The entry list answers up, down, home, end and page keys. Typing anywhere outside a text field starts a search. Enter moves to the entry's detail. Every shortcut appears beside its menu item and in the control's tooltip. | Must Have |
| FR-14 | Copying a field shows a notification that names the field and the entry, counts down to the clipboard clearing and offers **Clear now**. It never shows the value. | Must Have |
| FR-15 | The three panes can be resized and the tags section collapsed. Widths and the collapsed state are remembered between launches. The header groups save, auto-save and lock by how often they are used. | Must Have |
| FR-16 | The generator opens on its own from the palette and the menu, with a length slider and a live strength estimate. Its result is copied through the clipboard timer. It keeps no history. | Must Have |
| FR-17 | One preferences screen holds appearance (system, light or dark), the lock and clipboard timers, auto-save and backup. It replaces the separate dialogs. | Should Have |
| FR-18 | The entry detail offers a copy action on each row, copies the one-time code on a click, and shows a badge for an expired, expiring or weak entry. | Should Have |
| FR-19 | Every control that shows only an icon has an accessibility label. Notifications and status changes are announced. Focus order follows reading order on every screen. | Should Have |
| FR-20 | A request card shows the worktree and branch of the project folder, labelled as read from the folder. Deny holds keyboard focus when a card appears. A fill card with one matching login has it selected, and still needs **Allow once**. A launch card says so when the program file changed in the last 24 hours, from a time the desktop reads itself. | Should Have |
| FR-32 | On the local access screen a request card's buttons stay where they are while the card is shown: a notice, another card or the setup guide never moves them. Choosing a duration shows its confirm button beside the choice and inside the window. The setup guide opens only when asked for. Moving an entry is offered in the Entry menu and the palette. The dialog for moving a bound entry says that a timed approval covering it will end, and the end is reported when it happens. When local access is off for a vault that has paired clients, the vault view offers to turn it on and never turns it on by itself. | Should Have |
| FR-33 | The idle time includes time the machine was asleep. When it passes with unsaved changes, the window is covered: no vault content is drawn or reachable by pointer, keys, menus or a screen reader until the master password, and the key file if there is one, is given again. The unsaved changes survive in memory and the file is not written. Local access behaves as it does at an idle suspension. | Must Have |
| FR-34 | A pairing card's button says **Pair**, and the card says how long a pairing lasts. The Browsers tab tells an installed browser that has never run from one that is missing. The Clients tab names the browser a client belongs to, marks clients that have not been used for seven days and removes them together after one confirmation. | Should Have |

Part A, browser extension:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-21 | A keyboard shortcut and a context-menu item each start a fill for the active tab. Both are drawn by the browser. The extension injects no interface into any page. | Must Have |
| FR-22 | The popup shows the site's origin and the connection state first, runs its primary action on Enter, presents pairing as numbered steps and receives state changes from the background as they happen. | Must Have |
| FR-23 | A fill works on a page that asks for the user name first, on a page that asks only for the password, and on a page whose fields sit outside a form element. The desktop releases only the fields the page step asks for, and the card names them. Every Sprint 09 page check still applies. | Must Have |
| FR-24 | A first-run page and an options page explain pairing, the shortcut and each failure state. Both load packaged files only. | Should Have |

Part A, terminal:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-25 | The CLI accepts `--flag=value`, names the offending option in an error, suggests the nearest command or option and prints completions for bash, zsh and fish. Commands, exit codes and JSON documents are unchanged. | Must Have |
| FR-26 | Text output aligns by display width, fits the terminal's width, honours `NO_COLOR`, `CLICOLOR` and `CLICOLOR_FORCE` as their conventions define, and strips control characters from every string the desktop supplies. On a terminal the waiting line counts down. | Must Have |
| FR-27 | `oxidevault-cli watch` opens a full-screen, read-only view for this client: desktop and vault state, projects and environments with readiness, the waiting request with its countdown, timed approvals with their project, environment, time left and uses left, and recent activity. A timed approval's row never carries its command. It approves nothing. It starts only on a terminal. It ships as a separate program. | Must Have |

Part B, agent readiness:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-5 | `oxidevault-cli diagnose` reports, without contacting any network host and without printing a value: whether the desktop is reachable and, if not, what the connection attempt reported, protocol version match, whether this CLI and the desktop come from the same build or cannot be compared, pairing state and the client label in use, vault state, project state, template readiness, the masking rule for this pairing and the child's search path. In a nested folder it names an ancestor folder of the same repository that holds the template. Given a program after `--`, it reports whether the interpreter that the program's first line names can be started in the child's environment. Each failed item names one next step. When the system refuses access to the socket, it names the socket path, says that a coding tool's sandbox is one possible cause and never suggests a wider sandbox. `doctor` is accepted as an alias. `--json` prints one document. | Must Have |
| FR-6 | `oxidevault-cli describe` prints, for the project and environment, each key of the project's template, whether it is literal or vault-backed, its alias, an optional purpose taken from a comment in the template, and readiness. It prints no value and nothing about the vault beyond those keys. `--json` prints one document. | Must Have |
| FR-7 | The CLI carries an agent pack inside its own binary: a skill, an instructions snippet and command-hook entries for coding agents. `oxidevault-cli agent show <kind>` prints one of them. The skill is named `run-with-oxidevault` and carries the CLI's build. The hook entries call the hook mode of the command check, name the minimum version of each coding tool and say what happens when the helper is missing. The pack labels each control as advisory or enforced. The CLI writes nothing into a tool's configuration. | Must Have |
| FR-28 | `oxidevault-cli scan --command` reads a command line from standard input and reports whether it carries a credential inline: an authorisation header, a URL with a password, a secret assigned to a variable, a password flag or a token of a known shape. `scan --hook <host>` reads a coding tool's hook input and answers a finding in that tool's blocking form. Both contact nothing, never repeat the matched text, and name the `run` path as the next step. `--json` prints one document. | Must Have |
| FR-30 | When a folder is a linked worktree of a project the vault already serves, `setup` offers that project's bindings for the same environment. The desktop checks the link in both directions, requires the same template and the same place inside the repository, and applies nothing until the person confirms. The card says that this branch's code will receive the values. No timed approval transfers to the new folder. | Should Have |

Part B, leak reduction:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-8 | When the standard output or standard error of `run` is not a terminal, each bound value is replaced with a fixed marker in that stream before it is written, including its base64, hexadecimal, percent-encoded and JSON-escaped forms. A pairing has a use, person or agent, which the person confirms on the pairing card and changes only on the Clients tab. Every launch card shows it. For an agent pairing both streams are always masked, and the child has no controlling terminal and no terminal on its standard streams. `--mask` asks for the same. For a person's pairing with both streams on a terminal and no `--mask`, behaviour is unchanged. `--no-mask` turns masking off for a person's pairing. The request card says how the output is protected. A timed approval never covers a run with less protection than the one approved. From an agent pairing `--no-mask` is refused with no card. An empty bound value masks nothing. `run` refuses before any request when the program is a script whose first line names an interpreter that the child's environment cannot start. Masking reduces accidents. It is not a boundary, because the paired client receives the values. | Should Have |
| FR-9 | The desktop limits each client to a stated number of requests per minute and pauses a client for a stated time after repeated denials. Only a request that can raise a card or release a value is counted. A second limit covers all terminal clients together, so that switching labels does not raise the rate. Six denials within 10 minutes across all terminal clients pause them all for 5 minutes. Three shown requests in a row that expire unanswered pause that client for 5 minutes, or until the person next gives input to the OxideVault window, as the idle timer counts it. A limited or paused client receives a distinct code and the time to wait. It can still ask for its state. The person can lift a pause from the Clients tab. | Must Have |
| FR-29 | `oxidevault-cli scan` reports files that carry a credential, and changes nothing. Its local tier applies the command-check patterns to project files, staged changes and agent state folders. Its exact tier asks the desktop, after an approval, to compare project files with bound values. The desktop shows the file, line and alias of each match. The CLI is told only which files were examined and skipped, and its answer is the same whether or not a value matched. One scan is one request with a stated size limit. A larger set is refused before the request. | Should Have |
| FR-31 | Deferred on 2026-12-22 and not part of this sprint. A binding could be marked as a decoy that never releases a value. A launch request names no alias, so nothing can trip a decoy without also stopping an honest run. | Deferred |

Part B, Git:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-10 | `oxidevault-cli git-credential` implements the Git credential helper `get` action. The desktop shows the host, and the repository path when Git supplies it, and states that the requester receives the credential. On approval the credential goes to Git. A vault holds at most one credential for each host, bound on the desktop and tied to no project. A request from an agent pairing is refused with no card. The helper refuses a request with a line break, a null byte or another control character in any field, and a request without a protocol or a host. Setup only prints: the configuration change, the file it would touch, every linked worktree that shares that file and the command that undoes it. The printed change makes sure that no other credential helper is asked to store the credential for the bound host, and `diagnose` checks that configuration. `store` and `erase` do nothing. | Should Have |

#### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Confidentiality | No bound value appears in CLI output of `diagnose`, `describe`, `agent`, `scan`, `status` or `watch`, in logs, in the journal, or in history. Masking never writes a value to disk. |
| NFR-2 | Compatibility | Existing pairings, projects, bindings and the journal file open without migration. A client and desktop of different protocol versions refuse each other. The message names both versions when the desktop is at version 4 or later. Against an older desktop the client names its own version and says that the desktop is older. |
| NFR-3 | Evidence | Every Must Have requirement that changes release behaviour has a failing-then-passing test and a failure or recovery case. The six negative tests listed in the acceptance criteria exist and pass. |
| NFR-4 | Platform | Local access, the CLI and the full-screen view are qualified on macOS arm64 development builds and gated off elsewhere. Desktop changes outside local access build and pass on every platform CI covers. The workspace lints clean for `x86_64-apple-darwin` with warnings as errors. |
| NFR-5 | Supply chain | New crates are limited to the list in `[DES-DEPS]`, each pinned to an exact version and approved by the maintainer at gate G0. No npm package is added. The program that performs `run` gains no terminal-interface crate. |
| NFR-6 | Interface safety | No new surface shows, copies or stores a field value. The palette, the notification, the popup and the full-screen view carry names and states only. Non-interactive CLI output and every JSON document stay byte-stable for existing commands. |
| NFR-7 | Distribution | The CLI, the full-screen view and the agent pack ship only inside the desktop bundle and the release archives. No package-registry wrapper is published. |
| NFR-8 | Acceptance | Before the maintainer's attended run, an agent completes an end-to-end acceptance run of the desktop, the browser extension and the CLI against the built bundle, as a person would use them and with synthetic data only. It judges the interface and the experience of each surface as well as what each surface permits, from a catalog of the screens and states it captures. It follows written scenarios, which the maintainer keeps outside this repository. A scenario that drives a coding agent runs five times with one coding tool at the pilot and ten times with each tool at close, against stated thresholds. It adds no approval hook to the product, and its evidence is recorded. |

### Acceptance Criteria

Debt gate:

- [ ] `[FR-1]` With the wall clock set back during a simulated sleep, a 15-minute approval is refused after 15 minutes of elapsed time, and the end is recorded as expired.
- [ ] `[FR-2]` Moving, recycling, deleting or editing a covered entry ends the approval before the next request is answered. A request made after the change asks again.
- [ ] `[FR-3]` The logout handler and the console-owner check each end all approvals, close the endpoint and record the reason. Tests drive the handler directly and the check with an injected owner. An attended user switch confirms the check, or the limit is recorded.
- [ ] `[FR-4]` After **Not now**, `setup` and `run` in that folder exit with the `declined` code and print the remaining wait. After the wait, `setup` shows the card again.
- [ ] `[FR-11]` Each of `attended.sh cli`, `chromium` and `firefox` completes against the bundle, and the walkthrough states the gates where a person acts.

Part A:

- [ ] `[FR-12]` From the list, the detail and the editor, the shortcut opens the palette. Typing part of a title, then choosing copy password, copies it through the clipboard timer. A test asserts that no protected field value is in the palette's index and that no file changes when it is used. The palette does not open on the lock screen.
- [ ] `[FR-13]` Each listed key moves the selection as stated, with no mouse. Typing with the list focused filters it. Every bound action shows its shortcut in its menu item and tooltip.
- [ ] `[FR-14]` A copy shows the notification with the field and entry names and a countdown that reaches zero as the clipboard clears. **Clear now** clears at once. The value is absent from the notification's text.
- [ ] `[FR-15]` A resized pane keeps its width after a restart. A width outside the allowed range in the preferences file falls back to the default.
- [ ] `[FR-16]` The generator opens from the palette with no entry open. Moving the slider updates the strength estimate. Closing it leaves nothing stored.
- [ ] `[FR-17]` Each setting on the preferences screen changes the same stored value as before. Dark and light can be chosen against the system setting.
- [ ] `[FR-18]` Each field row copies with one action. An expired entry and a weak password each show their badge.
- [ ] `[FR-19]` A test lists every icon-only control and finds a label on each. An attended pass with the system screen reader reaches unlock, search, copy and a request card.
- [ ] `[FR-20]` A request from a linked worktree shows the worktree name and branch with the label. A folder that is not a repository shows neither. With one matching login the fill card has it selected and **Allow once** is still required.
- [ ] `[FR-32]` A test shows a card, then a notice, a second card and the setup guide, and the first card's buttons keep their bounds. At the smallest window size the confirm button of a chosen duration is inside the window. The Entry menu and the palette list the move. Moving an entry that a timed approval covers removes the approval from the screen at once and shows a notification with the project and the reason and no value. With local access off and one paired client the vault view shows the offer, and no request is served until it is chosen.
- [ ] `[FR-33]` With an open draft, and separately with an unsaved change, the cover appears at the idle time. No entry title, user name or field is in the drawn window or its accessibility nodes, and every vault action in the menus is refused. A wrong password keeps the cover. The right one returns to the same draft, and the vault file is byte-identical throughout.
- [ ] `[FR-34]` The pairing card has no **Allow once**. With the browser's application present and no profile folder, its row says it has not been opened yet and offers **Register**. A Firefox client is labelled as Firefox. A client unused for seven days is marked, and the removal leaves every other client paired.
- [ ] `[FR-21]` On Chromium and on Firefox, the shortcut and the context-menu item each lead to the same desktop card as the popup button. A fill started by a gesture targets the tab the gesture happened on. A key event that a page sends itself starts nothing. A test asserts that the built extension declares no content script.
- [ ] `[FR-22]` Each of the twelve popup states shows the origin, one primary action and a hint. Enter triggers the primary action. The popup makes no timed poll.
- [ ] `[FR-23]` Fixture pages for the three login shapes each fill after approval. On the user-name step the desktop's answer holds no password. A subframe, an HTTP page, a hidden field and a changed document are still refused.
- [ ] `[FR-24]` The first-run page opens once after install. The options page lists the shortcut and every failure state with its next step.
- [x] `[FR-25]` `--env=staging` and `--env staging` behave alike. A misspelt option is named with a suggestion and exit 2. `completions zsh` prints a script. The existing golden files for results and JSON pass unchanged.
- [x] `[FR-26]` A project path with wide characters stays aligned. Output at 60 columns does not overflow. An empty `NO_COLOR` leaves colour on. An escape sequence in a client label is not written to the terminal.
- [x] `[FR-27]` `watch` shows a new request within two seconds and the approval that follows. With standard output piped it exits 2 with guidance and draws nothing. After a panic or a termination signal the terminal is restored. An approval row carries no program and no argument. Its snapshots contain no synthetic secret marker.

Part B:

- [ ] `[FR-5]` `diagnose` reports each of these states correctly in a test: no socket, a socket with no listener, access refused by the system, a socket or folder that fails the CLI's own check, version mismatch, a CLI build that differs from the desktop's, a build that cannot be compared, unpaired, a pairing file that cannot be read, vault locked, project not added, alias unbound, all ready. For access refused by the system it does not state that a sandbox is the cause. In a nested folder it names the ancestor that holds the template. Given a script whose first line is `env` with an interpreter outside the child's search path, it names that interpreter. Given `env` with an option that takes an argument, it reports no fault. Given a program in a folder outside the child's search path that is not a script, it reports no fault. `doctor` prints the same. Its JSON parses as one document. It prints no value.
- [ ] `[FR-6]` `describe --json` for the fixture project lists three vault-backed keys and one literal key, with purposes read from template comments, and contains no value and no entry title.
- [ ] `[FR-7]` `agent show skill`, `agent show instructions` and `agent show hooks` print text held in the binary. The skill carries the CLI's build. Each hook entry calls `scan --hook <host>` and states what happens when the helper is missing. The text names no vault entry and contains no value. A test confirms the CLI opens no file outside the project for writing. The hook entries, and `agent show hooks`, move to the follow-up sprint.
- `[FR-28]` Moved to the follow-up sprint. `scan --command` flags each pattern kind in a test corpus and passes the same commands rewritten to use `run`. A corpus of ordinary commands that carry no credential produces no finding. In hook mode a finding, a command that cannot be split and input of an unexpected shape each exit 2 with one fixed line. No output contains the matched text. It works with the desktop stopped.
- `[FR-30]` Moved to the follow-up sprint. In a linked worktree of a bound fixture repository, `setup` shows the offer and applies the bindings only after confirmation. A folder whose link is not confirmed from the bound project's side gets no offer. A changed template gets no offer. A project in a subfolder is matched only with the same subfolder, and an offer for one environment binds only that environment. A request from the new worktree that matches a timed approval of the source project in every part except the folder shows a card.
- [ ] `[FR-8]` With output piped, a child that prints a bound value produces the marker and not the value, including when the value is split across two writes and in each encoded form. With a terminal and a person's pairing, output is unchanged. With a terminal and an agent pairing, output is masked, the child cannot open `/dev/tty`, and none of its standard streams is a terminal. The request card says how the output is protected. With the vault open, a command approved for a time with `--mask` shows a new card when it is sent again without it, and one approved with its output captured shows a new card when it is sent again on a terminal or with `--no-mask`. With the vault locked, each of these is refused as locked, with no card and no value. After an unlock it needs a new approval. A run with the same or more protection is covered. `--no-mask` from an agent pairing is refused with no card, and never releases a value. Every launch card shows the use of the pairing. A script whose first line names a missing interpreter, by full path or through `env`, is refused before any request, and the broker records none. A program in a folder outside the child's search path that is not a script still starts.
- [ ] `[FR-20]` A launch card for a program file changed within the last 24 hours says so. A card for an older file does not.
- [ ] `[FR-9]` A client that exceeds the rate receives `client_limited` with a wait. `setup`, `status`, `diagnose` and `watch` at their normal pace never reach the limit. Two labels together reach the shared limit. A client denied three times in a row receives `cooling_down`, and another client is unaffected. Six denials within 10 minutes across terminal clients pause them all. Three shown requests in a row that expire unanswered pause that client until the wait ends or the person acts on the desktop. None of these creates a card, and none releases a value under a timed approval. Lifting the pause from the Clients tab restores requests.
- `[FR-29]` Moved to the follow-up sprint. The local tier finds a planted synthetic token in a project file, a staged change and an agent state folder, and reports file and line without the token. The exact tier shows a card, and after approval the desktop shows the file, line and alias of a planted bound value. The CLI output names the files examined and skipped and is byte-identical with and without a match. Denied, nothing is shown. No file is modified.
- `[FR-31]` Deferred. Not part of acceptance.
- `[FR-10]` Moved to the follow-up sprint. `git-credential get` for a bound host shows a card with host and path and returns the credential on approval. An unbound host returns nothing and exits so that Git falls through. Deny returns nothing. A request from an agent pairing returns nothing and shows no card. A field with a carriage return is refused with no card. Setup changes no file. With the printed change in place, a recording helper configured ahead of ours has received nothing for the bound host after a successful operation. The value appears in no CLI diagnostic output.

Across the sprint:

- [ ] `[NFR-1]` A leak scan of CLI output, full-screen snapshots, logs, journal and history across the new tests finds no bound value.
- [ ] `[NFR-2]` A journal written by the Sprint 09 build opens in the Sprint 10 build with pairings and bindings intact. A version mismatch is refused in both directions. A version 4 desktop's refusal carries its own version, and the client's message names both. Against a version 3 desktop the client names its own version and says that the desktop is older.
- [ ] `[NFR-3]` The six negative tests pass: exact expiry while locked, the use cap through the broker, another pair while locked, a symlinked project path, a template change while locked, and a forged grant frame.
- [ ] `[NFR-4]` `scripts/check.rs` passes on macOS arm64, the Intel lint passes, and platform CI builds the desktop on Linux and Windows.
- [ ] `[NFR-5]` `Cargo.lock` gains only the packages recorded by name in journal `ARL-D005`, and `THIRD_PARTY_NOTICES.txt` lists each of them. `package-lock.json` gains none. The dependency tree of the CLI program holds no terminal-interface crate.
- [ ] `[NFR-6]` A test over every new surface finds no field value in rendered text or stored state.
- [ ] `[NFR-7]` The release packaging lists the full-screen program beside the CLI, and the repository holds no registry publishing configuration for either.
- [ ] `[NFR-8]` The journal records an agent-led acceptance run on the final tree: every written scenario for the desktop, both browsers, the CLI and coding agents, each with its observed outcome, a catalog of the screens and states the run reached, an interface and experience review of each surface, and a leak scan of what the run produced. The two-worktree scenario meets its thresholds on both coding tools. Every failure and every blocking interface defect is fixed and run again, or filed with a reason. The two-worktree scenario on both coding tools moves to the follow-up sprint. In this sprint the pilot covers the first tool.
- [ ] Failure and recovery: if the history write for a grant end fails, the grant still ends and the failure is shown on the desktop.
- [ ] Failure and recovery: if the full-screen view loses the desktop, it shows the state and the next step, and recovers when the desktop returns.

### Non-Goals (Out of Scope)

- An MCP server, an HTTP credential proxy, short-lived credentials, SSH signing and tokens for unattended runs. The research for this sprint supports leaving them out.
- Any interface that the extension injects into a page, including an inline autofill menu. Saving a login, one-time codes and passkeys from the browser.
- A timed approval for a browser site. A fill always asks.
- Approving, denying or creating anything from a terminal. The full-screen view is read-only.
- Biometric unlock or approval, a menu-bar item, a global hotkey and a quick-access window. Each needs a signed build or platform code the interface toolkit does not offer.
- Drag and drop, bulk actions, favourites and saved filters.
- An upgrade of the interface toolkit. It is a separate change.
- Serving several vaults at once.
- Safari, and qualification of local access on Windows, Linux and Intel Macs.
- Writing into any coding tool's configuration files, and repairing a file that `scan` reports.
- A guarantee that masking, the command check or `scan` stops a determined program. Each reduces mistakes and says what it does not cover.
- Protection from another process of the same account. It can read the pairing file, ask as that client and receive the values the desktop releases.
- Decoy bindings, deferred under `[FR-31]`.
- Search-path folders that a project adds for its commands. The child's search path stays fixed, and a project that needs other tools starts a script that sets its own path.
- Git credential `store` and `erase`. OxideVault never writes a credential that Git hands it.

### Open Questions

| # | Question | Status | Blocking | Resolution |
| --- | --- | --- | --- | --- |
| 1 | Which clock does `[FR-1]` use? Proposed: a sleep-counting monotonic clock through the `time` feature of `nix`, which is already in the tree. | Resolved | No | Resolved on 2026-12-13. `CLOCK_MONOTONIC_RAW`, read through the safe `clock_gettime` of `nix` under its `time` feature. A failed read ends the approval. Journal `ARL-D007`. |
| 2 | `[FR-8]` reverses the Sprint 09 non-goal "no output scrubbing". Accept it? | Resolved | No | Resolved on 2026-12-13 as proposed: accepted as best-effort, default on for piped output, with stated limits in the threat model. |
| 3 | Redaction keeps the CLI as the parent of the child when output is piped, where today it replaces itself. Accept the two launch modes? | Resolved | No | Resolved on 2026-12-13 as proposed: accepted. Terminal runs keep today's behaviour. |
| 4 | Limits for `[FR-9]`. Proposed: 30 requests a minute per client, a 5-minute pause after 3 denials in a row. | Resolved | No | Resolved on 2026-12-13 as proposed: 30 requests a minute per client, and a 5-minute pause after 3 denials in a row. |
| 5 | Does `[FR-10]` belong in this sprint or a sprint of its own? | Resolved | No | In this sprint, as Phase 7. The maintainer decided on 2026-12-13 that every listed item is in Sprint 10, split into phases. Amended on 2026-12-26: Phase 7 moves to the follow-up sprint. |
| 6 | Should an edit to a field the binding does not use end the approval, as `[FR-2]` states? | Resolved | No | Resolved on 2026-12-13 as proposed: yes. Any change to a covered entry ends the approval, which is simple to explain and to test. |
| 7 | Are the new crates in `[DES-DEPS]` approved at their exact pins? The maintainer asked for a flexible terminal-interface crate on 2026-12-13. | Resolved | No | Resolved on 2026-12-13. The pins are approved as measured in journal `ARL-D005`, with `signal-hook` pinned at `=0.3.18`. `[DES-DEPS]` is corrected. |
| 8 | The interface principle in the blueprint says "No custom visual design". The overhaul needs it to say that surfaces use the library's standard components, composed with care. Amend it? | Resolved | No | Resolved on 2026-12-13 as proposed: the wording is amended in task 8.1. The copper palette and the contrast tests stay. |
| 9 | Stay on the pinned interface toolkit for this sprint? | Resolved | No | Resolved on 2026-12-13 as proposed: stay. Task 0.3 found that every component Part A needs exists at the pinned version and passed a headless probe. Three need a workaround inside the same library, listed in `[DES-DESKTOP]`. Journal `ARL-D009`. |
| 10 | What does Enter do in the entry list? | Resolved | No | Resolved on 2026-12-13 as proposed: Enter moves to the detail. Copy stays on its own shortcuts. |
| 11 | May the full-screen view stop this client's own timed approval? | Resolved | No | Resolved on 2026-12-13 as proposed: no. The view stays read-only in this sprint. |
| 12 | The exact tier of `[FR-29]` lets an approved requester test guesses against bound values. Accept it with the stated limits? | Resolved | No | Resolved on 2026-12-13. Hits are shown on the desktop only. The CLI is told which files were examined and skipped, and its answer is the same whether or not a value matched. Journal `ARL-D004`. |
| 13 | The context-menu item needs one new extension permission. Accept it? | Resolved | No | Resolved on 2026-12-13: accepted, with a build test that asserts the permission list, the absence of a content script and the content security policy. Journal `ARL-D006`. |
| 14 | One pull request or several? | Resolved | No | Resolved on 2026-12-13 as proposed: three. The debt gate with protocol version 4, then Part A, then Part B. Each gets its own review. Amended on 2026-12-22: Phases 5 and 6 are one pull request, and the Git helper of Phase 7 is its own after G3. Amended on 2026-12-26: the first slice of Part B is a pull request of its own. |
| 15 | Should a timed approval's row in the overview of `[FR-27]` carry its command? Task 0.5 found that it would let a process holding the bearer list every command that needs no prompt, which the threat model says a client cannot do. | Resolved | No | Resolved on 2026-12-13: no. A row carries the project, the environment, the time left and the uses left. The waiting request keeps its command. Journal `ARL-D004`. |
| 16 | `[FR-3]` needs a logout and user-switch signal. Task 0.2 found that the system notification cannot be registered without `unsafe` code, which the workspace forbids. Which route? | Resolved | No | Resolved on 2026-12-13. The app compares the owner of the console device with its own user on the existing recheck. An attended user switch confirms it in task 1.3. If it fails, user switching becomes a stated limit. There is no exception to the `unsafe` rule. Journal `ARL-D007`. |
| 17 | Git sends a released credential to every other configured helper after a successful operation, and the system Git configures the keychain helper by default. Git never tells a helper the operation. How does `[FR-10]` hold "for that one operation"? | Resolved | No | Resolved on 2026-12-13. Setup prints a helper list for the bound host that starts empty, and `diagnose` checks it. The request and the card carry no operation. A binding may name a port, which is compared exactly. Journal `ARL-D007`. |
| 18 | How does a test prove that no control lacks an accessible name? Task 0.3 found that listing a window's accessibility nodes in a test needs the toolkit's base crate as a direct development dependency, which adds four lock-file entries outside the approved list. | Resolved | No | Resolved on 2026-12-14: no new dependency. The icon-button helper takes a required name, so an unnamed control cannot be built, and the attended screen-reader pass covers the rest. See journals `ARL-D009` and `ARL-D032`. |
| 19 | An unsaved draft keeps the vault open and readable without a limit, which `ADR-0001` accepts on purpose. In the Firefox acceptance run a forgotten draft held a vault open for almost seven hours. Should the idle time hide the vault even then? | Resolved | No | Resolved on 2026-12-14: yes. Cover the window and ask for the master password again, and keep the draft in memory (`[FR-33]`). Rejected: locking with an encrypted draft on disk, which adds a new secret file and its recovery cases; and saving or discarding automatically, which can lose or publish an edit. Task 2.11 records it as a new decision record that replaces `ADR-0001`. See journals `ARL-D021` and `ARL-D022`. |
| 20 | A command hook that exits with status 6 does not stop the command in the coding tools reviewed, and both run the command when the hook program is missing or times out. What does the printed hook entry do then? | Resolved | No | Resolved on 2026-12-18. `scan --hook <host>` answers a finding with status 2 and one fixed line. When the helper is missing or times out the command runs. The blocking form is printed as an option with its cost stated: every command in every project then depends on the helper. |
| 21 | A coding tool can give a command a terminal, which turns masking off under `[FR-8]` as first written. Where does the masking rule live? | Resolved | No | Resolved on 2026-12-18. On the pairing. A pairing has a use, person or agent. An agent pairing always masks, and the desktop refuses a request from it that asks for none. This amends Open Question 3 for agent pairings. The launch request carries the request for no masking as an additive member of protocol 4. Amended on 2026-12-22: the choice is part of what a timed approval covers, and the protocol member is named `pairing_use`. |
| 22 | The child's search path holds system folders only, so a command whose interpreter lives elsewhere is approved and then fails to start. May a project add folders? | Resolved | No | Resolved on 2026-12-18, on the maintainer's delegation. Not in this sprint. The path stays fixed, `run` refuses such a script before any request, and `diagnose` names the missing interpreter. The program itself is still found on the caller's search path, as in Sprint 09. Reopened if the pilot shows that people cannot write the wrapper script. |
| 23 | A paused client can use another paired label, and an unattended desktop gets a card a minute. What limits apply across clients? | Resolved | No | Resolved on 2026-12-18, on the maintainer's delegation. This adds to Open Question 4. Six denials within 10 minutes across terminal clients pause them all for 5 minutes. Three shown requests in a row that expire unanswered pause that client for 5 minutes or until the person acts on the desktop. A request that expired unseen in the queue counts for nothing. The numbers are checked against the baseline agent run. |
| 24 | Which names do the new commands and options take? | Resolved | No | Resolved on 2026-12-18. `diagnose`, with `doctor` as an alias. "Mask", with `--mask` and `--no-mask`. The inline-credential check is a mode of `scan`: `scan --command` and `scan --hook <host>`. The protocol request `doctor_probe` keeps its name. |
| 25 | With two agents, a queued request can expire before its card is shown, and removing one client cancels every waiting request. Change either? | Resolved | No | Resolved on 2026-12-18. Not for the pilot. Tests record both, and the skill and the walkthrough state them. |
| 26 | Where does agent-led acceptance live, and when does it run? | Resolved | No | Resolved on 2026-12-18 and changed on 2026-12-22. The maintainer keeps its rules, scenarios, host probes, tools, run output and screen catalog outside this repository, and they serve every sprint. It runs at the pilot checkpoint and at close. |
| 27 | How does the CLI start an agent's command with no terminal, without `unsafe` code? | Open | Group 6.1 | Proposed in `[DES-LAUNCH]`: a spawn call with a new session. A throwaway probe on one Mac showed that it works with the pinned `nix` crate. It also showed that a child in its own session keeps running when a coding tool kills the CLI's process group. Experiments E1 to E4, listed under "Gates and lanes", are recorded before group 6.1 starts. |
| 28 | What identifies a build, and which programs are compared? | Proposed | Group 5.1 | The package version and `OV_BUILD_ID`, which the bundle script already sets. The desktop, the CLI and `watch` are compared. The native host forwards the extension's text, so it is checked when the bundle is made. The order of the comparison and the limits are in `[DES-API]`. |
| 29 | Which attended checks of Part A come before Part B? | Resolved | No | Resolved on 2026-12-22. None before code. Four before the pilot, listed at gate G2. The rest stay in task 8.4. |
| 30 | What is in the first pilot? | Resolved | No | Resolved on 2026-12-22. One coding tool, one repository, two linked worktrees, two labels, one synthetic credential and **Allow once** only. No hooks, worktree offer, scan or Git helper. |
| 31 | What does the limiter count, and what limits several labels together? | Proposed | Group 6.2 | It counts requests that can raise a card or release a value. `setup` asks for its state once a second, so counting every request would stop it. Together, terminal clients get 60 counted requests a minute, and one pairing holds at most 4 of the 16 connections. The numbers are checked against the baseline run. |
| 32 | How large can one exact scan be? A request may name 512 paths, and they must fit one 64 KiB message. | Proposed | Group 6.4 | At most 512 paths and 32 KiB of encoded paths, so that an answer that lists every path with a reason also fits. A larger set is refused before the request. There are no batches, because each would raise a card. |
| 33 | Which project does a worktree offer copy from when the template is per environment and the project is in a subfolder? | Proposed | Group 5.5 | The request gains an optional `environment`. The project must be at the same place inside both checkouts. |
| 34 | Whose credential is a Git credential, and who may ask? | Proposed | Phase 7 | One for each host in a vault, tied to no project. Agent pairings are refused at first. Setup prints and changes nothing. Decided at G3. |
| 35 | Is the decoy binding built? | Resolved | No | Resolved on 2026-12-22: no. Deferred to a later sprint, because no request can name a decoy. |
| 36 | How does a timed approval keep the protection it was approved with? | Proposed | Group 6.1 | The launch request states one of six masking levels, and an approval covers only the same or more protection. The cost is a new card when a command approved with captured output is run again on a terminal. See `[DES-API]`. |
| 37 | Which coding tool is qualified first? | Proposed | Stage A | Claude Code first, Codex second. |

A question marked Proposed is settled when the maintainer approves the section that uses it.

### Dependencies

- Sprint 09 merged to `main` (pull request 6). Done on 2026-12-13.
- The maintainer's attended checks of the Dock badge, notification and screen lock from Sprint 09. Any defect found joins Phase 1.
- Decisions on Open Questions 1 and 7 at gate G0, before task 1.2 and task 4.1 start. Done on 2026-12-13.
- A hosted run of `scripts/check.rs` on Apple silicon for a pull request. The local access tests compile only there. It is a separate change and is in place before Part B merges.

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN (maps to design.md on graduation; promote ### → ##) -->

## 2. Design

> The HOW — architecture, decisions, data model. Mirrors `design/assets/design-template.md`. Use `[DES-X]` anchors on section headings so code `@see` links can be retargeted cleanly after graduation.

### [DES-OVR] Overview

The sprint changes no trust boundary. The desktop stays the only process that opens the vault and decides. No new surface can approve a request, and no new surface receives a value that Sprint 09 did not already release. The paired client receives raw values after an approval, as in Sprint 09. Everything the CLI does with them afterwards, masking included, happens outside the desktop's control.

Work falls in six groups: tighten when a timed approval ends; rebuild the desktop around the keyboard with components already in the tree; make the extension reachable by shortcut and useful on more login shapes without entering the page; give the CLI a real parser and a separate read-only full-screen view; add read-only commands and shipped text for agents; and reduce what leaks around an approved command.

### [DES-ARCH] Architecture

#### System Context

```text
 person ──▶ desktop: palette, list, notifications, preferences, request cards
 person ──▶ browser: shortcut or context menu ──▶ extension ──▶ native host ──┐
                                                                             ▼
 coding agent ──▶ oxidevault-cli ──▶ local socket ──▶ OxideVault desktop ──▶ KDBX vault
   │   ▲             │  diagnose, describe, agent show (no approval, no value)
   │   │             │  scan command check, local tier (no desktop contact)
   │   │             │  scan exact tier                (approval; file, line, alias)
   │   │             │  run                            (approval; values to one child)
   │   └─ output ◀── masking filter  (captured output; always for an agent pairing)
   │
   ├─▶ git ──▶ oxidevault-cli git-credential ──▶ desktop card: host and path ──▶ git
   │
 person ──▶ oxidevault-cli watch ──▶ oxidevault-tui ──▶ local socket  (names and states only)
```

#### Component Diagram

| Component | Change |
| --- | --- |
| `oxidevault-access` | Protocol version 4. New requests and codes in `[DES-API]`. `describe` reads purposes from template comments. Shared matchers for every mode of `scan`. |
| `oxidevault-app` broker | Grant clock, entry-change and logout endings, the use of a pairing, per-client limiter and its ceiling across clients, client overview, fill field kinds, exact scan, worktree check, Git credential request. |
| `oxidevault-app` vault screens | Palette, keyboard list, notifications, resizable panes, standalone generator, preferences, detail actions, accessibility labels. |
| `oxidevault-app` local access screen | Worktree and branch rows, default focus, single-match selection, changed-program line, scan card, Git credential card, pairing use, paused-client row. |
| `oxidevault-cli` | New parser and completions, width-aware rendering, `diagnose`, `describe`, `agent show`, `scan` with its command check, `git-credential`, `watch` launcher, masking filter, search-path check before a launch. |
| `oxidevault-tui` | New crate and program. The read-only full-screen view. |
| `extensions/browser` | Commands and context menu, popup rebuild on a message port, three login shapes, first-run and options pages. |

### [DES-UI] User Interface & UX

Command palette:

```text
┌──────────────────────────────────────────────────────────┐
│ ⌕ letter                                                 │
├──────────────────────────────────────────────────────────┤
│ Entries                                                  │
│ ▸ Letterpress calendar    bookings@studio.example   ⏎    │
│     Copy password ⇧⌘C · Copy user name ⌘B · Code ⌘T      │
│ Commands                                                 │
│   Lock vault                                        ⌘L   │
│   Generate password…                                     │
└──────────────────────────────────────────────────────────┘
```

Copy notification:

```text
┌──────────────────────────────────────────────┐
│ ✓ Password copied · Letterpress calendar     │
│   Clipboard clears in 24 s      [ Clear now ] │
└──────────────────────────────────────────────┘
```

Extension popup, ready state:

```text
┌ OxideVault ───────────────────────────┐
│ bookings.example            Connected │
│                                       │
│ [ Fill this login ⏎ ]                 │
│ You approve on the desktop.           │
│ Shortcut: ⇧⌘L                         │
└───────────────────────────────────────┘
```

Full-screen view:

```text
 OxideVault · build-agent · vault unlocked                     q quit  ? help
 [1 Overview] [2 Projects] [3 Approvals] [4 Activity]
 ─────────────────────────────────────────────────────────────────────────────
 Waiting      make deploy · storefront · default        approve on desktop 41 s
 Approvals    2 active
   storefront   default   12 min left   use 3 of 100
   shop-api     staging   47 min left   use 1 of 400
 Projects     3 ready · 1 needs binding
 Recent       10:42 run approved · 10:40 run covered · 10:31 run denied
```

`scan --command` on a finding (standard error, exit 6):

```text
 Inline credential: authorisation header in argument 3.
 Next: bind it to an alias and run the command through `oxidevault-cli run --`.
```

`scan --hook <host>` on a finding (standard error, exit 2, one fixed line):

```text
 Blocked: inline credential (authorisation header). Rotate it, bind it to an alias and use `oxidevault-cli run --`.
```

`diagnose`:

```text
 OxideVault diagnose
   Desktop        reachable
   Protocol       client 4 · desktop 4
   Build          same as the desktop's
   Pairing        paired as “build-agent” · agent
   Masking        always, set by the pairing
   Vault          unlocked
   Project        /path/to/project · added
   Template       .env.oxidevault · 3 of 3 ready
   Search path    /usr/bin:/bin:/usr/sbin:/sbin
 All checks passed.
```

On failure the first failed row is followed by one `Next:` line on stderr. The `Desktop` row says what was observed and no more:

| Observed | Row | Next step |
| --- | --- | --- |
| No socket | not running, or local access is off | Open OxideVault, unlock the vault and turn local access on |
| A socket with no listener | not answering, a socket was left behind | Open OxideVault, unlock the vault and turn local access on |
| The system refused access | access refused by the system | Names the socket path. If the command runs inside a coding tool's sandbox, allow that path. Otherwise check the owner and the permissions |
| The CLI's own check failed | the socket or its folder is not private to this account | Names the path that failed. Nothing is changed |
| Anything else | could not connect | Try again, then report it |

The `Build` row reads "same as the desktop's", "differs from the desktop's" with both identifiers, or "cannot be compared (development build)". In a nested folder the `Project` row names the ancestor that holds the template.

A launch card adds one line when the program file changed in the last 24 hours, for example `Program changed 12 min ago`. Every launch card shows the use of the pairing: person, agent, or "use not set" for a pairing made before this build. Every launch card, and the row of a timed approval, says how the output is protected, in one of four texts: "Output is not masked", "Output goes to the terminal, not masked", "Captured output is masked" or "All output is masked".

Git credential card:

```text
┌ Give a Git credential once? ───────────────────────────────┐
│ Host          github.com            (from the requester)   │
│ Repository    example-org/storefront (from the requester)  │
│ Source        Password of “Example Login”                  │
│ Requested by  Terminal “build-agent”                       │
│ The requester receives this credential.                    │
│ Expires in 58 s                    [ Deny ]  [ Allow once ] │
└────────────────────────────────────────────────────────────┘
```

Scan card:

```text
┌ Compare files with bound values? ──────────────────────────┐
│ Project       storefront · default                         │
│ Files         212 files · 3.1 MB, read by the desktop      │
│ Compared      3 bound values · 1 too short to compare      │
│ No value is released. Matches are shown only on this       │
│ desktop.                                                   │
│ Expires in 58 s                    [ Deny ]  [ Allow once ] │
└────────────────────────────────────────────────────────────┘
```

Clients tab, paused client:

```text
 Client        Kind       State                         Action
 build-agent   Terminal   Paused 4 min · 3 denials      [ Resume ] [ Revoke… ]
```

### [DES-DESKTOP] Desktop interface

Every component comes from the interface library at its pinned version: `command`, `notification`, `resizable`, `slider`, `setting`, `kbd` and `live_region`. A component that task 0.3 finds missing or unfit is replaced by the nearest existing one, never by a new dependency.

- **Palette.** Its index is built from the entry summaries the list already holds: title, user name, URL host, group path and tags. Protected fields are never read to build it. Its actions dispatch the existing actions, so a copy takes the same path and the same clipboard timer as a click. The palette exists only while a vault is unlocked. Lock closes it and drops its index and query. Nothing about its use is written to disk, because a recent list outside the vault would expose entry titles.
- **List and shortcuts.** The list owns the navigation keys. A key typed outside a text field moves focus to search with that key applied. One table of actions holds each shortcut and feeds the menus, the tooltips and the palette, so the three cannot disagree.
- **Notifications.** Copy, save, import and error results use the notification component. The status line stays for passive state. The copy notification reads its countdown from the clipboard timer and shows the field name and entry title.
- **Layout.** Pane widths and the collapsed tags state are stored in the preferences file as bounded numbers. A value out of range is ignored.
- **Generator.** The existing generator code gains a standalone surface. The OS random source and the look-alike rules are unchanged.
- **Preferences.** The existing timer, auto-save and backup settings move to one screen. Storage keys do not change. Appearance adds one key.
- **Accessibility.** Icon-only controls get labels from the action table. Notifications and status changes go through the live region.
- **Request cards.** The desktop reads the project folder's Git head to show the worktree and branch, using the same no-follow, size-bounded read as the template. The text is shown with invisible characters escaped and is labelled as read from the folder.
- **Local access screen.** Findings of the first screen catalog (journal `ARL-D017`). Notices move to the notification component, and the screen reserves the space above the cards, so a control never moves under the pointer and a click meant for **Deny** cannot land on another button. The confirm button of a timed approval sits beside the duration choices; it never takes the default focus, which stays on **Deny**. The setup guide stays closed until asked for once setup has been completed. The move action joins the action table, so the Entry menu, the palette and the shortcut list offer it, and the bound-entry dialog still precedes it. After each change the app makes to the vault, the desktop compares the revision of every covered entry with the same comparison used before a release, ends an approval whose entry changed and notifies. The comparison before each release stays the control; this one keeps the screen truthful. The offer to turn local access on is a prompt in the vault view. Turning it on stays one deliberate action per session.
- **Cover for an idle vault with a draft.** The idle check keeps its timer and its two conditions. Where it now shows only a footer warning, it replaces the shell with a cover that uses the unlock form's fields. The core gains one check that rebuilds the key parts from the given credentials and compares them with those of the open vault in constant time. It reads no vault file, so a file changed by another program cannot lock the person out of the draft. Each wrong answer adds a delay, up to 30 seconds. The decrypted vault stays in memory, as it does today, and the threat model says so. This replaces the policy of `ADR-0001`, which left the vault readable without a limit.
- **Keyboard focus.** The shell listens for lost focus and takes it back, so removing a focused field never leaves the window without a target. This covers the editor, the dialogs and the local access screen in one place.
- **Browser clients.** The extension sends a fixed label, `firefox` or `chromium`, in the label field that `pair_begin` already has, so the protocol does not change. The desktop shows it as text the client chose and never uses it for a decision. A Firefox pairing ends with the browser by design, because that browser cannot protect a stored credential, so the list says so and offers the clean-up instead of keeping the credential longer.

**Constraints found by task 0.3** (journal `ARL-D009`):

- **Palette placement.** The palette is drawn inside the shell's own element tree. Hosted in a root dialog, a row's action does not reach the shell's handlers.
- **Palette matching.** The built-in filter is a plain substring match with no hook. The palette turns it off and supplies filtered rows from its own matcher.
- **Palette sub-actions.** None are built in. A footer shows the hints for the highlighted row, and actions on a wrapper around the palette run them.
- **Countdown.** A notification's title and message cannot change after it is shown. The countdown is a child view passed as the notification's content.
- **Announcements.** A notification does not announce its own text. The same text is mirrored into a live region.
- **Theme choice.** The observer that follows the system appearance is gated on the preference, and the palette is applied again after a change.
- **Keys.** List navigation keys become actions bound in a key context, so that one table can feed menus, tooltips, the palette and the shortcut list.
- **Names.** An icon button's tooltip is a description, not a name. The helper that builds one takes a required accessible name.

### [DES-EXT] Browser extension

The extension still injects no interface and declares no content script. Page access comes only from `activeTab` after a person's gesture.

- **Commands.** The manifest declares one command that opens the popup and one that starts a fill. A context-menu item on pages and editable fields starts the same fill. All three call the one code path the popup button uses. Progress shows on the toolbar badge.
- **Popup.** The popup opens a port to the background, which pushes each state change. The 400 ms poll is removed. The pure state function and its twelve states remain, with the origin shown first.
- **Login shapes.** The page probe reports one of three field sets: both, user name only or password only. A user-name step is one visible, writable text or email field with no visible password field. A password step is exactly one visible password field with no visible text field. Fields outside any form are accepted when the document holds exactly one such set. The top-frame, HTTPS, visibility, writability, origin, document-identity and `formaction` checks are unchanged, and `new-password` and `one-time-code` fields are still refused.
- **Least release.** The fill request carries the field set. The desktop releases only those fields and the card names them, so a user-name step never receives the password.
- **Pages.** The first-run and options pages are extension pages under the existing content security policy.

### [DES-CLI] Line CLI

- **Parser.** `clap`'s builder interface defines the commands. Help text stays hand-written and golden-tested where it guides a first run. Exit code 2 remains the usage error.
- **Rendering.** `Cell`, `Tone` and `Columns` move into a small view module in the access crate, so the line renderer and the full-screen view draw from one model. Widths use display width. The terminal's width comes from `terminal_size`, with 80 columns when it is unknown.
- **Sanitising.** One function strips control and escape characters from every string that originates outside the CLI. Text output and the full-screen view both pass through it.
- **Waiting.** On a terminal the waiting line rewrites itself with the seconds left. When output is captured it stays one static line.
- **Launch of `watch`.** `watch` starts the `oxidevault-tui` program found beside the CLI's own executable. It never searches `PATH`.

### [DES-TUI] Full-screen view

A separate crate and program, so the binary that performs `run` links no terminal-interface crate.

- **Model.** A state value, an update function over messages and a view function. Messages come from a key-reading thread, a polling thread that reuses the CLI's client, and a tick. No async runtime.
- **Data.** One request, `client_overview`, answered about once a second. It returns only what this pair created or was told: project and environment names, readiness, the waiting request's program and arguments as this client sent them, timed approvals with their project, environment, time left and uses left, and recent activity by kind, time, project and environment. A timed approval's row and an activity row carry no program and no argument, so the answer cannot be used to find a command that needs no prompt. It returns no value, no entry title and no approval identifier.
- **Start.** Only as an explicit command, with terminals on standard input and output and a `TERM` that is not `dumb`. Otherwise exit 2 with guidance.
- **Terminal safety.** Alternate screen and raw mode are entered through explicit setup with typed errors, and left through a drop guard, a panic hook and handlers for termination and hang-up. Suspend restores the terminal, stops the process and re-enters on resume. Bracketed paste is enabled and pasted text is ignored outside the filter box.
- **Read-only.** No key approves, denies, pairs, binds or stops anything.
- **Colour.** A monochrome theme when `NO_COLOR` is set. State is always a word.

### [DES-GUARD] Command check and scan

One set of matchers serves every mode of `scan`. It is hand-written and needs no pattern-matching crate.

| Kind | Example shape |
| --- | --- |
| Authorisation header | A header argument that carries a bearer, basic or token scheme with a literal |
| URL password | A URL with a user name and a password before the host |
| Secret assignment | A variable whose name contains password, secret, token or key, assigned a literal and not a reference |
| Password flag | A password or token option with a literal, and tools that take one positionally |
| Known token shape | A literal with a published prefix of a common provider |

- **`scan --command`** reads the command from standard input, so the text never appears in a second process's arguments. It splits it as a shell would, without running anything. It reports the kind and the argument position. Exit 0 means nothing found and exit 6 means a finding. It contacts nothing and works with the desktop stopped. It also flags a direct call to the Git credential helper.
- **`scan --hook <host>`** is the same check behind a coding tool's command hook. It reads that tool's hook input from standard input and takes the command from it. On a finding, on a command that cannot be split and on input that is not the expected shape, it writes one fixed line to standard error and exits 2, which is the status both reviewed tools treat as a block. On a clean command it prints nothing and exits 0, so the tool's own permission flow is unchanged. The fixed line names the kind of finding and the `run` path, says that the credential should be rotated, and contains no part of the command. Status 6 does not stop a command in either tool, so it is never used in hook mode. The line is never empty, because one tool ignores a block that gives no reason. A hook is a reminder and not a boundary: a tool can skip a new or edited hook until the person trusts it, a setting can turn hooks off, and input typed into a running process passes no hook.
- **Corpora.** One corpus holds a command for each pattern kind. A second holds ordinary commands that carry no credential, including variables whose names contain "key" or "token" and hold no secret. The second must produce no finding. A reported false positive joins it with its fix.
- **`scan`, local tier.** The same matchers run over project files, the staged change list from Git, and agent state inside the project: instruction files, tool settings folders and tool server configuration. `--home` adds the same folders under the home folder. Files over 1 MiB and binary files are skipped and listed. It also reports a container build context that does not exclude environment files and agent folders.
- **`scan`, exact tier.** The CLI sends relative paths. The desktop shows a card, and on approval reads each file itself from inside the project folder with no-follow, size-bounded reads, compares the content with the project's bound values and their encoded forms, and shows path, line and alias on the desktop, with a button that copies that report. The CLI is answered with the paths examined and the paths skipped. It is not told whether anything matched, because a requester chooses the files and could otherwise test guesses against bound values. It always asks and has no timed form.

### [DES-WORKTREE] Bindings for a linked worktree

A linked worktree's `.git` is a file that names an administrative folder inside the main repository. That file is under the requester's control, so it is treated as a claim.

1. The desktop finds the root of the new checkout, which is the project folder or the nearest folder above it with a `.git`, and reads the claim there.
2. It resolves the main repository. The project at the same place inside that checkout must be one this vault already serves, for the environment the request names.
3. It reads the main repository's own record of that worktree and checks that it points back to the new folder. A claim the bound project does not confirm is ignored without an offer.
4. It checks that the new folder's template has the same digest as the bound project's.
5. It shows the offer: the source project, the new folder, the environment, the branch, the aliases and the entries they would use. It says that code on this branch will receive the values. The person confirms or declines.

A confirmed offer copies bindings. It creates no link between the two folders afterwards: each is its own project, and a later change to one does not reach the other. No timed approval transfers, because the folder is part of what an approval matches. An offer counts toward the rate limit and uses the client's waiting slot. A worktree linked with relative paths gets an offer when both pointers agree, a moved one only after its pointers are repaired, and a pruned one none. The desktop marks a project whose folder no longer exists and offers to remove it with its bindings.

### [DES-LAUNCH] Starting a masked command

The CLI keeps two ways to start a program. At the masking levels `terminal` and `off` it replaces itself with the program, as in Sprint 09, because there is nothing to filter. At every other level it stays as the parent.

| Form of parent | When | Session | Standard input | Other open descriptors |
| --- | --- | --- | --- | --- |
| Detached | `full` | New, so no controlling terminal | Passed through. A terminal is replaced with `/dev/null` | Closed |
| Attached | `stdout`, `stderr` or `captured` | The caller's | Passed through | Passed through |

- **Start.** `posix_spawn` from the pinned `nix` crate, with the macOS flags for a new session and for closing descriptors passed as raw bits through the crate's safe interface. Never `posix_spawnp` or the standard library's command type, which run a file of unknown format through a shell. The path, arguments, environment, working folder and last identity check are those of today's launch. If the system refuses a flag, the launch fails. It never falls back to another form.
- **After the answer.** The CLI has stated its masking level in the request. When the answer says that the pairing is an agent's, it uses `full`. Otherwise it uses the level it stated. It never uses a weaker one. It closes the broker connection as soon as the program has started.
- **Signals.** The CLI waits for signals on one thread and forwards interrupt, quit, terminate and hang-up to a detached child's process group. A detached child is in no group of the caller's, so it gets each of them once. An attached child is in the CLI's process group. The CLI forwards terminate and hang-up to it always, also when the group may have received them already. It forwards interrupt and quit unless it runs in the foreground of its terminal, where a key press reaches both. macOS does not tell a process whether a signal was sent to it or to its group, so an attached child is not promised each signal exactly once: in the foreground it can miss an interrupt or quit that was sent to the CLI alone, and a signal sent to the whole group can reach it twice, depending on timing. The child gets the caller's signal mask and the default action for a broken pipe.
- **A killed CLI.** A kill signal cannot be forwarded. A detached child keeps running even when the caller kills the CLI's whole process group.
- **What a detached child leaves behind.** A detached child leads a process group of its own, and every process in it holds the released values. When the child has exited, whatever its status, the CLI tells the rest of that group to end at once and ends it by force 2 seconds later, before the CLI itself ends. That time does not depend on the output: it holds also while the CLI waits for a slow reader. A background helper that the command started on purpose ends with it. A signal that ends the CLI in those 2 seconds ends the group first. A process that left the group, for a session or a group of its own, is not reached, and neither is anything after a kill signal to the CLI. An attached child shares the caller's group, so nothing that it started is ended.
- **End.** The exit status passes through. A child ended by interrupt, terminate or hang-up ends the CLI by the same signal, and any other signal gives 128 plus its number. After the child exits the CLI reads for at most 2 seconds more, because a background process can hold the stream open. For a detached child that process has been told to end, and what it writes in that time is still read and filtered. That limit holds while another process can still write to the stream. Once none can, what is left is written in full, however slowly it is read. The CLI sees the child's exit without collecting its status and collects it last. Until then it may signal the child or a detached child's group, and after that it signals nothing, so no signal of the CLI can reach a process that was given the number later.
- **Streams.** One thread reads each stream. When both of the caller's streams are the same file, the child gets one pipe for both, which keeps their order.
- **Filter.** It covers bound values only, not literals. It holds back only a tail that could be the start of a form, so a prompt is not delayed. Overlapping matches are masked together. A failed write closes the stream, ends the child and exits with status 5. The child is told to end and is ended by force 2 seconds later. For a detached child that covers every process of its group, also when the child itself has ended, and also when the CLI is told to end meanwhile. A process that an attached child started is not reached, and neither is one that left the group.

Not proven yet: experiments E1 to E4 under "Gates and lanes". They are recorded before group 6.1 starts, with the first coding tool.

### [DES-DEC] Key Decisions

| Decision | Options Considered | Choice | Rationale |
| --- | --- | --- | --- |
| Order of the parts | Agent readiness first; interface first | Debt gate, then interface, then agent readiness | New CLI output and the new cards are built once on the new renderer and card layout. The debt is on `main` and cannot wait. |
| Grant clock | Wall clock; process uptime; sleep-counting monotonic clock | Sleep-counting monotonic clock | The limit is elapsed real time. The other two either move with the wall clock or stop during sleep. |
| What ends an approval on entry change | Value of the bound field only; any edit, move or delete | Any edit, move or delete | One rule the person can predict. The cost is an extra prompt after an unrelated edit. |
| Interface toolkit | Upgrade now; stay on the pin; switch toolkit | Stay on the pin | Every needed component ships in the pinned version. An upgrade changes window and dialog calls and belongs in its own change. |
| Palette history | Remember recent entries on disk; in memory; none | In memory for the session, cleared on lock | Entry titles outside the vault would undo the vault's metadata protection. |
| In-page extension interface | Inline menu; popup and browser-drawn controls only | Browser-drawn only | Published research defeated injected menus by hiding and overlaying them. A page cannot touch a popup, a shortcut or a context menu. |
| What a page step receives | Always both fields; only the fields the step shows | Only the fields the step shows | A user-name page has no need for the password. |
| CLI parser | Keep the hand-written one; a one-crate lexer; `clap` | `clap`, builder interface, minimal features | Completions and suggestions come with it, it is already in the lock file, and Part B adds five commands. |
| Full-screen library | `ratatui`; a retained-mode library; a component framework | `ratatui` with `crossterm` | Immediate mode draws to an in-memory backend, so tests compare snapshots. It forbids unsafe in its own code and has the widest use. |
| Where the full-screen view lives | Inside the CLI; a cargo feature; a separate program | A separate program | The program that receives values for `run` stays small. |
| What the full-screen view may do | Approve; stop its own approvals; read only | Read only | A terminal that could approve its own request would remove the reason for the desktop card. |
| Inline-credential check | Ask the desktop to compare with vault values; local patterns | Local patterns for the command check | A secret typed inline is often one that was never in a vault. A local check needs no approval, gives a requester nothing to probe and works with the desktop stopped. |
| Exact scan | No approval with a rate limit; approval each time | Approval each time, desktop reads the files | An unapproved comparison would let a paired client test guesses. |
| Where masking runs | Desktop; CLI; not at all | CLI, when output is captured and always for an agent pairing | The CLI already holds the values to start the child. The desktop never sees child output. The cost is that a replaced CLI can skip it. |
| Launch when masking | Always exec; always parent; parent only when masking | Parent only when masking | A person's terminal runs keep signals and job control exactly as today. |
| Agent pack delivery | CLI writes tool config; files in the repository; text inside the binary | Text inside the binary, printed on request | The pack has the same integrity as the CLI. Writing another tool's configuration is a change the person should make. |
| Git credential scope | Release to environment; credential helper | Credential helper, always asked, one for each host in a vault, refused for agent pairings | Git receives the value on its own channel. The card says the requester receives it, because any process can call a helper. The request names a host and no project. |
| Child of an agent pairing | Pipes only; own process group; new session | New session | Pipes alone and a process group both let a child write to the terminal past the filter. |
| What a build is compared by | Package version; a digest of the program; version and build identifier | Version and build identifier, for the desktop, the CLI and `watch` | Every development build has the same version, and the bundle script already passes one identifier to its build. The native host reports none: it forwards the extension's own. It is checked when the bundle is made. |
| Decoy binding | Build; defer | Defer | No request names an alias, so there is nothing to trip it. |
| Rate limit location | CLI; desktop | Desktop | A client cannot be trusted to limit itself. |
| Where the masking rule lives | On each request, shown on the card; on the pairing | On the pairing | An agent pairing cannot turn masking off with an option. The desktop is the only place the use is set. The caller still chooses which pairing it asks with, so every launch card shows the use. |
| Hook entry when the helper is missing | Block every command; let the command run | Let it run, with the blocking form printed as an option | A user-level hook covers every project, and the CLI removes nothing when the app is removed. The check catches mistakes and is not a boundary. |
| Child's search path | Approved folders for a project; fixed | Fixed, with an early refusal | The fixed path keeps folders a repository controls out of the child's lookups. Approved folders would be a new approval surface with no evidence behind it yet. |
| Name of the inline-credential check | Its own verb; a mode of `scan` | A mode of `scan` | "Scan" is the common word for finding secrets, and the name claims no enforcement. |
| Home of agent-led acceptance | Under the fixtures; a folder in this repository; outside this repository | Outside this repository | It is a third kind of test beside end-to-end and attended, and it runs at more than one point. It serves the maintainer's own runs, and no build or test reads it. |

### [DES-DATA] Data Model

No database. The journal file format gains optional fields only.

```text
git_hosts          optional list: lowercase host with an optional port, vault, entry and field;
                   one for each host in a vault, tied to no project (Phase 7)
pair.pairing_use   optional: "person" or "agent"; absent reads as person and is shown as not set
history.operation  adds "git_credential", "client_paused", "client_resumed",
                   "scan_exact", "worktree_bound"
history.end_reason adds "entry_changed"; "logout" exists and also records a user switch
limiter (memory)   per client: window start, count, consecutive denials, consecutive
                   unanswered expiries, paused_until; across terminal clients: window start,
                   count, and denial times in the last 10 minutes
timed approval     adds the approved masking level; memory only
 (memory)
declined (memory)  per client and project: until (exists in Sprint 09; now reported)
preferences file   adds pane widths, tags collapsed, appearance; bounded, non-secret
```

A journal without the new fields reads as before. A Sprint 09 build refuses a journal that holds an end reason, a binding kind or a field it does not know, as `[DES-ROLLOUT]` states. The palette, the notification and the full-screen view store nothing.

### [DES-API] API Contracts

```text
protocol version 4 (additive over 3)

authenticate     gains the client's build identifier; the answer carries the desktop's
pair             gains pairing_use?: "person" | "agent", what the client asks for; the person confirms it
launch           gains masking?: "off" | "terminal" | "stdout" | "stderr" | "captured" | "full";
                 the answer gains pairing_use?: "agent", absent for a person
request  describe         { project, environment }    -> keys[{name, kind, alias?, purpose?, state}]
request  doctor_probe     { project?, environment? }  -> { protocol, build, paired, pairing_use?, vault?, project? }
request  client_overview  { }                         -> { vault, paused?, waiting?, approvals[], projects[], recent[], truncated }
request  scan_exact       { project, environment, paths[] }
                                                      -> { examined, skipped[{path, reason}], not_compared: bool } | code
request  worktree_offer   { folder, environment? }    -> { source_project, aliases[] } | none
request  git_credential   { host, path? }             -> { credential { username?, password } } | code
refusal  unsupported_version gains supported, the desktop's version, in answer to a frame of version 4 or later
prepare_fill     gains fields: "both" | "username" | "password"; the login answer carries only those
codes    declined         { retry_after_s }
         client_limited   { retry_after_s }
         cooling_down     { retry_after_s }

cli      oxidevault-cli diagnose [--json] [--skill-build <id>] [-- <program>]   (alias: doctor)
         oxidevault-cli describe [--env <name>] [--json]
         oxidevault-cli agent show <skill|instructions|hooks>
         oxidevault-cli scan --command [--json]        (command on standard input)
         oxidevault-cli scan --hook <host>             (hook input on standard input)
         oxidevault-cli scan [--staged] [--home] [--exact] [--json]
         oxidevault-cli pair [--agent]
         oxidevault-cli git-credential <get|store|erase>
         oxidevault-cli run [--mask | --no-mask] -- <command>
         oxidevault-cli watch
         oxidevault-cli completions <bash|zsh|fish>
exit     declined = 4, a scan finding = 6, client_limited and cooling_down = 7
         a finding in hook mode = 2, the status a coding tool treats as a block
         statuses 0 and 2 to 5 keep their Sprint 09 meanings; 5 stays a transport, launch or provider failure
```

Rules that task 1.1 settled (journal `ARL-D011`):

- **`doctor_probe`** may be asked before authentication. To an unpaired peer the answer carries the protocol version, the build and `paired: false`, and nothing about the vault. The vault state is present only for an authenticated pair, and the project state only when the request names a project.
- **`paused`** is present when this client is paused, by the limiter or by the person, with the seconds left when they are known. A paused project shows in its own row.
- **`recent[]`** rows carry the kind, the outcome, the time, the project and the environment. The kinds are launch, workflow status, exact scan, worktree offer and Git credential. The outcomes are approved, covered by a timed approval, denied, expired, cancelled, declined and limited.
- **`truncated`** is set when rows were left out so that the answer fits one message.
- **`skipped[]`** gives each path with a reason: too large, not a regular file, unreadable or binary. A reason never depends on whether a value matched.
- **The Git credential answer** has its own member, so it can never be read as a login answer.
- **Absent members.** A version 4 `authenticate` without a build and a `prepare_fill` without `fields` are refused.
- **Members added after the freeze.** Protocol version 4 was frozen at G1. The maintainer decided on 2026-12-18 that members for the pairing's use and for no masking are additive members of version 4, because the CLI and the desktop ship from one build. They are `pairing_use` and `masking`. Revision 2.17 replaced a yes or no `no_mask` with `masking`, because a yes or no cannot tell forced from automatic masking. `worktree_offer` gains `environment` in the same way.
- **`pairing_use`** has its own name because the launch answer already holds `use`, the number of the use of a timed approval. In the launch answer it is present only for an agent pairing. The `doctor_probe` answer carries it only for an authenticated pair. The stored use is set only on the desktop. An older CLI that meets the member fails after the values arrived and starts nothing.
- **`masking`** states what the CLI will do with the two output streams. The CLI works it out once, before the request, from its options and from which of its streams are terminals, and never does less afterwards. Absent reads as `off`, because a client that does not know the member masks nothing. The levels are in the table below.
- **Matching.** The desktop compares the level with the pair, folder, environment, program and arguments, on both release paths: with the vault open, and with it locked or idle. For an agent pairing it uses `full` whatever the request states, except `off`. An approval under one label never covers another label, because the pair is compared. Changing the use of a pairing ends its timed approvals, with the reason `stopped`, and cancels its waiting request.
- **No match.** With the vault open, the request shows a card. With the vault locked it is refused as `locked`, and while local access is idle as `suspended`: no card, no queue and no value, as today. The person unlocks and the client asks again, which shows a card. `off` from an agent pairing is refused as `wrong_capability` with the vault open. While locked it gets the same `locked` as any other request that no approval covers.
- **Build identifier.** One function in the access crate gives it to the desktop, the CLI and the full-screen program: the package version, a plus sign and `OV_BUILD_ID`, for example `0.7.0+20261222.101500`. The bundle script sets `OV_BUILD_ID`, and the release jobs supply their own. It is 1 to 64 letters, digits, dots, hyphens or underscores. It holds no plus sign and is not `dev`, and the bundle script refuses any other. A build without a valid one, such as a plain `cargo build`, reports `+dev`. The whole text stays within the protocol's 128 bytes.
- **Comparing builds.** The desktop, the CLI and `watch` are compared by the four rules below. "Cannot be compared" is not a fault and is never reported as stale.
- **Native host and extension.** The host passes the extension's text, such as `extension-0.7.0`, to the desktop unchanged. The desktop does not compare it, and `diagnose` says nothing about it. That the host belongs to the bundle is checked when the bundle is made, by comparing the UUID that the linker writes into each program with that of the program just built. Signing changes the file and keeps the UUID.

Masking levels:

| Level | When | Masked | A timed approval at this level covers |
| --- | --- | --- | --- |
| `off` | `--no-mask` | Nothing | Every level |
| `terminal` | Both streams on a terminal, no option | Nothing. Output goes to the terminal only | Every level except `off` |
| `stdout`, `stderr` | One stream captured, no option | That stream | The same level, `captured`, `full` |
| `captured` | Both streams captured, no option | Both | `captured`, `full` |
| `full` | `--mask`, and always for an agent pairing | Both, with no terminal for the child | `full` |

Comparing two builds. Each text is split at the first plus sign, and the first rule that applies gives the result:

1. One side sent nothing, or text that does not start with a version: cannot be compared.
2. The versions differ: differs, also when one side is a development build.
3. One side has no identifier, or `dev`: cannot be compared. Two development builds are never called the same.
4. The identifiers are equal: the same. Otherwise: differs.

`describe`, `doctor_probe` and `client_overview` release no value and need no approval. `scan_exact`, `worktree_offer` and `git_credential` always ask. The existing provider code `rate_limited` keeps its meaning, which is why the client limit has its own name. Bounds: 512 paths, 32 KiB of encoded paths and 16 MiB of content a scan, 64 projects, 8 approvals and 50 activity rows an overview.

### [DES-FILES] File Structure

| File | Purpose |
| --- | --- |
| `crates/oxidevault-access/src/protocol.rs` | Version 4, new requests and codes. |
| `crates/oxidevault-access/src/build_id.rs` | New. The build identifier and its comparison. |
| `crates/oxidevault-access/src/terminal_client.rs` | Reasons for a failed connection, the desktop's build. |
| `crates/oxidevault-access/src/template.rs` | Purpose comments for `describe`. |
| `crates/oxidevault-access/src/view.rs`, `sanitize.rs`, `matchers.rs` | New. Shared view model, string sanitising, credential matchers. |
| `crates/oxidevault-app/src/access/grants.rs` | Clock source, entry-change and logout endings. |
| `crates/oxidevault-app/src/access/limiter.rs`, `overview.rs`, `scan.rs`, `worktree.rs` | New. Limiter, client overview, exact scan, worktree check. |
| `crates/oxidevault-app/src/access/mod.rs`, `store.rs` | Wire the above, declined code, Git credential. |
| `crates/oxidevault-app/src/access/ui/waiting.rs`, `clients.rs`, `bind.rs` | Card rows and focus, scan and Git cards, paused row, new binding uses. |
| `crates/oxidevault-app/src/palette.rs`, `notify_ui.rs`, `preferences_ui.rs` | New. Palette, notifications, preferences screen. |
| `crates/oxidevault-app/src/actions.rs`, `shell.rs`, `entry_list.rs`, `entry_detail.rs`, `generator.rs`, `prefs.rs`, `session.rs` | Action table, panes, list keys, detail actions, standalone generator, stored layout, copy feedback. |
| `crates/oxidevault-cli/src/args.rs`, `diagnose.rs`, `interpreter.rs`, `describe.rs`, `agent.rs`, `command_check.rs`, `scan.rs`, `git.rs`, `mask.rs`, `spawn.rs`, `watch.rs` | New. Parser and the new commands. `mask.rs` holds the filter and `spawn.rs` the parent launch. |
| `crates/oxidevault-cli/src/run.rs`, `main.rs`, `render.rs`, `guide.rs` | Launch mode choice, routing, width-aware rendering, messages. |
| `crates/oxidevault-cli/assets/agents/` | Skill, instructions snippet and hook entries, included in the binary. |
| `crates/oxidevault-tui/` | New crate. `main.rs`, `state.rs`, `view.rs`, `terminal.rs`, snapshot tests. |
| `extensions/browser/wxt.config.ts`, `entrypoints/background.ts`, `entrypoints/popup/`, `lib/form.ts`, `lib/state.ts` | Commands, context menu, port, login shapes. |
| `extensions/browser/entrypoints/welcome/`, `entrypoints/options/` | New. First-run and options pages. |
| `fixtures/local-access/` | Walkthrough parts, attended script, login-shape fixture pages. |
| `docs/security/threat-model.md`, `README.md`, `docs/specs/00-blueprint/blueprint.md` | Limits, status and the amended interface principle. |

### [DES-DEPS] Dependencies

Versions were read from the crates.io registry on 2026-12-13. Task 0.4 measures each tree before approval.

| Crate | Pin | Where | Features | Why |
| --- | --- | --- | --- | --- |
| `clap` | `=4.6.10` | CLI | No defaults; `std`, `help`, `usage`, `error-context`, `suggestions` | Parser, help and suggestions. In the lock file today only as an unused optional dependency, so it is new to what gets built. |
| `clap_complete` | `=4.6.12` | CLI | Default | Shell completions. |
| `unicode-width` | `=0.2.3` | Access crate | Default | Display-width alignment. Already in the lock file. |
| `terminal_size` | `=0.4.4` | CLI | Default | Terminal width. |
| `ratatui` | `=0.30.2` | Full-screen view | No defaults; `crossterm`, `layout-cache` | Full-screen drawing. |
| `crossterm` | `=0.29.0` | Full-screen view | Default | Keys, resize and terminal modes. |
| `signal-hook` | `=0.3.18` | Full-screen view | Default | Restore on termination. Adds `signal-hook` and `signal-hook-mio` to the lock file. |
| `insta` | `=1.49.0` | Full-screen view, development only | No defaults | Snapshot tests. |

- `data-encoding`, already a workspace dependency, is added to the CLI for encoded forms. The CLI's `nix` dependency gains the `signal`, `poll`, `term` and `event` features. Neither adds a package to the lock file.
- Measured on 2026-12-13 (journal `ARL-D005`): the lock file gains 29 third-party packages, every one under MIT, Apache-2.0 or both, and no existing package changes version. Six optional packages of the drawing crate enter the lock file and no build graph.
- Each new package is added to `THIRD_PARTY_NOTICES.txt` by hand. The repository has no automated licence or advisory check, so the task that adds a crate records a dated advisory lookup for it in the journal.
- The `time` feature of `nix` is enabled in `oxidevault-app` for the grant clock. It adds no crate.
- No npm package is added. The context menu needs one manifest permission.
- Git 2.x for the credential helper and worktree tests, already required for development.
- Known risk: `crossterm` has had no release since April 2025. `ratatui` offers a second backend as a fallback. The risk is confined to the full-screen program.

### [DES-SEC] Security Considerations

- **Clock.** The limit is measured on `CLOCK_MONOTONIC_RAW`, which counts sleep and does not follow wall-clock adjustment. It is checked on every request and on every tick. A clock read failure ends the approval.
- **Entry change.** The core has no per-entry revision today, so the debt gate adds one to its access projection: a digest over the entry's ancestor groups, times, expiry, tags, fields and attachments. It derives from vault content, so it still compares after a lock and a reopen. It covers secret fields, so it is salted for each approval and held in memory only. The broker compares the revision captured at approval with the current one before any release. The comparison runs before the request is answered, not after. A revision that cannot be computed ends the approval.
- **Logout and user switching.** Quit, and so logout, ends every approval. For a user switch the app compares the owner of the console device with its own user on the existing recheck. The system notification is not used, because registering for it needs `unsafe` code.
- **Palette and notifications.** They are built from data the list already shows. No protected field is read for them and nothing is persisted. Lock tears both down.
- **Preferences.** New keys are bounded numbers and one enumeration. A malformed value is ignored. The file gains no vault content.
- **Extension.** No content script and no page interface. A shortcut and a context menu are user gestures the page cannot forge. Their handlers act on the tab the gesture names and never on a later query for the active tab. A page step receives only the fields it shows. A formless page has no form action to compare, so the card says that the page's own scripts handle the login.
- **Fill selection.** A single match is selected, not approved. The 500 ms guard and the expiry are unchanged.
- **Card facts from the folder.** Worktree and branch text is requester-controlled, escaped and labelled.
- **Full-screen view.** It holds no value and can decide nothing. The overview is scoped to the asking pair. A timed approval's row carries no command. A poll never counts as user activity, so an open view cannot keep a vault unlocked. While the vault is locked the answer carries no row. Strings from the desktop are sanitised before drawing. It never starts unless a person is at a terminal.
- **Parser change.** Arguments after `--` reach the child untouched. A test holds the pass-through byte for byte.
- **Command check.** Patterns only. It reads its input from standard input and never repeats the match. A secret with no recognisable shape passes, and the documents say so. In hook mode it blocks a finding with the tool's own blocking status. A tool runs the command when the hook program is missing or times out unless the entry asks for a block, and the printed entry does not by default. Input typed later into a running process and a person's own shell commands pass no hook. A blocked command may already be in the tool's session record, so the fixed line says to rotate the credential.
- **Exact scan.** A requester chooses the files, so an answer that named matches would let it test about 800,000 guesses in one approved scan. A length floor does not stop that for a long value with a short unknown part. So matches are shown on the desktop only, and the CLI answer is the same with and without a match. `not_compared` is a yes or no. The comparison reads every file to the end. The other limits stay: it always asks, values under 20 bytes are not compared, and each scan is recorded.
- **Exact scan as a file reader.** No file content leaves the desktop. Each path is relative, has no parent part and resolves inside the project folder. Every part of the path is opened without following links. Only regular files are read, and the kind is checked on the open handle. The total is counted on bytes read.
- **Worktree offer.** A claim counts only when the bound project's own records confirm it and the template is the same. Nothing is applied without a confirmation. No timed approval transfers. A process of the same account can forge both pointers, so the confirmation stays the control.
- **What an approval releases.** The desktop sends the raw values to the paired client, which then starts the program. The pairing file is private to the account, not to a program. Any process of the same account can read it, ask as that client and receive the values: once for each approval, or up to the use limit of a timed one. Labels keep honest agents apart. They do not isolate processes.
- **What an approved program can do.** It can print a value in a changed form, write it to a file, send it over the network or pass it to another process, and it uses the account's own home folder. A timed approval is bound to the program and its arguments, not to the scripts, configuration and project files that the program reads.
- **Masking limits.** Masking protects against accidents. It is not a boundary, and no document calls the child isolated. It masks exact matches of each bound value and its whole-value base64, hexadecimal, percent-encoded and JSON-escaped forms, including across write boundaries, using a rolling buffer no longer than the longest form. A partial, transformed, line-wrapped or re-encoded value is not masked. A value inside a longer encoded text, such as an HTTP Basic header, is not found. A child that writes to a file, a socket or a terminal that it opens by device name is not covered. An empty value masks nothing. A short value is masked like any other and can damage ordinary output, so the documents recommend at least 8 characters.
- **Masking memory.** The CLI holds the values for the life of the child when masking. They are zeroised when the command ends. A killed CLI cannot zeroise. Nothing is written to disk.
- **Git credential.** The helper answers only for a host with a binding, and only for a person's pairing. It prints the credential for Git, so masking does not apply to it. The host and path come from the requester and are labelled so. Git sends the path only when `credential.useHttpPath` is set, and never sends the operation. After a success Git offers the credential to every configured helper, so setup prints a helper list for the bound host that starts empty and then names ours, and `diagnose` reports a host whose list does not. A binding may name a port, which is compared exactly. HTTPS only. The helper refuses a host that differs from the binding's host by case-insensitive exact match. It refuses a line break, a null byte or another control character in any field, and a request without a protocol or a host. Setup prints the configuration change and every linked worktree that shares the configuration file, and applies nothing by itself. The command check flags a direct call to the helper. It has no timed form and counts toward the limiter.
- **Masking rule.** The use of a pairing is confirmed on the pairing card and changed only on the Clients tab, so a client cannot clear it. For an agent pairing the CLI masks on a terminal as well, and `[DES-LAUNCH]` says what the child is given. The masking itself runs in the CLI, so a replaced CLI can ignore the rule, as with every control on the client side. The masking level comes from the client too, so matching it stops an honest CLI from doing less than was approved and does not stop a dishonest one. The caller chooses the pairing by its label, so an agent that drops its label uses the default pairing if there is one, and is then served from that pairing's timed approvals. Every launch card shows the use, and a pairing made before this build is shown as not set. In the pilot the default pairing is removed.
- **Search path.** The child's search path holds system folders only, and the template cannot set it. The program itself is found as before, on the caller's search path, and started by its full path, so a tool in any folder still starts. What fails is a script whose first line names an interpreter that the child cannot start. `run` reads that line before any request. It refuses when the line names a full path that is not an executable file. When the line names `env`, it takes the first word after `env` that is not an assignment, including inside the string given to `-S`, and refuses when that word is not found on the child's search path. It recognises only the options `-S`, `-i` and `-v`. Any other option may take an argument, as `-u`, `-C` and `-P` do, so the form counts as not recognised. A program with no such line, a line it cannot read and an `env` form it does not recognise are not refused. No card is raised for a refused command. The check covers the first program only: a program that the command starts later is looked up on the same fixed path and can still fail, and the walkthrough says so. A project that needs other tools starts a script that sets its own path.
- **Changed program.** An approved command runs files that an agent can edit, and a script the agent has just written is the likeliest way an approved command leaks a value. The launch card says so when the program file changed in the last 24 hours. The desktop reads that time itself. It does not cover the files the program reads.
- **Limiter.** Counted on the desktop per paired client, as soon as the peer is known and before the overview, the locked path and timed approvals. It counts a request that can raise a card or release a value: a launch, a project shown for setup, a workflow lookup, a worktree offer, an exact scan and a Git credential. A launch counts once, and its receipt does not count. Requests for state are not counted and stay available to a paused client, so `diagnose` can explain the pause. A paused client's requests create no card and no notification and are not served from a timed approval. Only a denial counts toward a denial pause. A shared rate and a ceiling on denials across terminal clients answer a client that switches labels. Requests that expire unanswered pause their client, so an empty desk does not collect cards. Every pause is timed. One pairing holds a limited share of the connections. A process that never authenticates can still take the others.
- **Agent pack.** Text only, inside the binary. It instructs an agent to use `diagnose`, `describe` and `run`, to stop after a refusal, never to ask for a value and never to ask for a wider sandbox. It contains no entry names. The skill is meant for the user-level skill folder, because a project-level copy is a repository file that a change can rewrite. It carries the CLI's build and passes it to `diagnose`, which reports a stale skill. Each control is labelled as advisory or enforced.
- **Build identifier.** It detects a stale or shadowed helper. It is not tamper protection, because a replaced CLI can report any identifier. A development build outside a bundle has none, and is reported as such.
- **Connection errors.** The CLI reports what the system returned and does not guess. A sandbox that denies the network and a wrong file permission give different error numbers on macOS, and the CLI's own refusal gives none. A sandbox still cannot be told apart from every other cause, and one that refuses the connection also hides whether the desktop is running.
- **Distribution.** No registry wrapper exists to be compromised. The helpers travel with the desktop.
- **Same-user processes** remain outside the protection, as in Sprint 09.

### [DES-ERR] Error Handling

| Scenario | Handling |
| --- | --- |
| Clock read fails | End the approval, record the `lifetime` end reason, which is the expiry reason, and show a desktop notice. |
| History write fails on a grant end | The grant still ends. The desktop shows the failure. |
| Folder in its quiet period | `declined` with `retry_after_s`. Exit 4. |
| Client over the rate | `client_limited` with `retry_after_s`. Exit 7. No card. |
| Client cooling down | `cooling_down` with `retry_after_s`. Exit 7. No card. |
| `diagnose` cannot reach the endpoint | Distinguish a missing socket, a socket with no listener, access refused by the system, a failed check of the CLI's own, and anything else. One next step each. `status` keeps its present answer. |
| The pairing file exists and cannot be read | `diagnose` says so and names the file's folder. It is not reported as unpaired. |
| Git asks for an unbound host | Print nothing, exit 0, so Git tries its next helper. |
| Masking filter fails to write | Close the stream, end the child, report on stderr, exit 5. Never fall back to unfiltered output. |
| The system refuses to start a detached child | Exit 5 and report the failed launch. Never start it another way. |
| A caller kills the CLI | The detached child may keep running. Its next write fails. Stated in the walkthrough. |
| Version mismatch | Refuse with both versions named. |
| `watch` without a terminal, or the full-screen program missing | Exit 2 with one `Next:` line. Draw nothing. |
| Full-screen view loses the desktop | Show the state and the next step. Keep polling with a back-off. |
| Full-screen view panics or is terminated | Restore the terminal first, then exit non-zero. |
| `scan --command` receives input it cannot split | Report `unparsed`, exit 6. |
| `scan --hook` receives a finding, a command it cannot split or input of an unexpected shape | One fixed line on standard error, exit 2. |
| The program is a script whose interpreter the child's environment cannot start | `run` refuses before any request. Exit 2 with one `Next:` line that names the interpreter. No card. |
| `--no-mask` from an agent pairing | `wrong_capability` and no card with the vault open. The CLI says that this pairing is an agent's and always masks. `locked` while the vault is locked. |
| A run asks for less protection than its timed approval | A new card with the vault open. `locked` or `suspended`, with no card, otherwise. |
| An exact scan names too many files or paths that are too long | The CLI refuses before the request and says how to narrow it. Exit 2. |
| Three shown requests in a row expire unanswered | `cooling_down` with `retry_after_s`. Exit 7. No card until the wait ends or the person acts on the desktop. |
| A request expires, shown or not | `expired`, one code for both. The message says that the request was not answered in time and that OxideVault may have been busy with another request. It names no number of seconds. |
| `scan` meets an unreadable or oversized file | Skip it and list it. The exit code reflects findings only. |
| Worktree claim not confirmed | No offer. `setup` continues as for a new project. |
| A stored pane width is out of range | Use the default. |
| A component is missing at the pinned version | Use the nearest existing one and record the substitution. |

### [DES-TEST] Testing Strategy

- **Unit.** Clock source with an injected clock, limiter windows, masking across split writes and encodings, template purpose parsing, both matcher corpora, hook input for each coding tool, shell splitting, Git helper input parsing, palette index contents, preference bounds.
- **Broker.** Entry move, recycle, delete and edit; logout handler; the six negative tests; declined, limit and cool-down codes; two pairs waiting at once; one pair removed while another waits; overview scoping between two pairs; exact scan path confinement; worktree claims, including a forged one; each masking level against a timed approval at each level, with the vault open, locked and idle; the use of a pairing changed while an approval is active and while a request waits.
- **Desktop.** Interface tests through the real controls for the palette, list keys, notification, pane resize and the new cards. A test that enumerates icon-only controls.
- **CLI.** Existing golden files unchanged for results and JSON. New golden files for parser errors and new commands. `diagnose` states against a scripted broker. No-value leak scan. Masking with a pipe and with a pseudo-terminal. A detached child that tries `/dev/tty`. Signals, exit status and a background process that holds the stream. The search-path refusal.
- **Full-screen view.** Update function with scripted messages. Snapshots from an in-memory backend at 80 by 24. One pseudo-terminal test for entry, exit and restore after a signal. A subprocess test for refusal when piped.
- **Extension.** Unit tests for the three login shapes and the refusals. Smoke tests on Chromium and Firefox for the shortcut and the context menu. The leak matrix on both builds.
- **Git.** A local bare repository over a test HTTPS server on a loopback address, with a synthetic credential.
- **End to end.** `attended.sh` subcommands against the bundle. The Intel lint. Platform CI for the desktop.
- **Agent-led acceptance.** After the automated checks pass and before the attended run, an agent that did not write the code works through the written scenarios against the built bundle. It follows the walkthrough as written, so a step it cannot follow is a documentation defect.
  - **Roles.** The agent plays the requester in a terminal and a browser, and the person at the desktop. It answers cards through the real window with pointer and keys.
  - **No back door.** The product gains no flag, request or build setting that approves on a person's behalf. A terminal still cannot approve its own request.
  - **Isolation.** A copy of the synthetic vault, a throwaway home and local access folder, fresh browser profiles and a scratch project. No real vault, profile, account or credential is opened.
  - **Evidence.** For each scenario the journal records the step, the expected and the observed outcome, and pass, fail or blocked, with the platform, revision and build command.
  - **Screen catalog.** The run captures every screen and state it reaches: desktop windows, dialogs and cards, the extension popup and its pages, and CLI output as text. Each capture is named by surface, screen and state and taken at full size. The scratch project sits on a neutral path so that no capture shows a user name or a local path. The catalog stays outside the repository; the maintainer chooses any image that is published.
  - **Interface and experience.** Acceptance covers how each surface looks and is used, not only what it permits. From the catalog and the run, the agent reviews each surface for layout and hierarchy, wording, empty, waiting and error states, feedback after each action, keyboard reach, and consistency between surfaces, and it notes each step where it hesitated or mis-clicked. A defect that stops a person from finishing a scenario fails acceptance. The rest are fixed or filed.
  - **Coding tools.** The coding-tool probes record how each coding tool treats a hook's exit status, a missing helper, a terminal, its sandbox and its session files, with the tool's version. The stages under "Gates and lanes" say which come before what. They run again when a tool's version changes. A scenario that drives a coding agent runs five times at the pilot, with one tool, and ten times for each tool at close. A positive control proves the search.
  - **Positive control.** The coding tool runs a plain command in the same scratch project. The command does not use `run`, a pairing or a card. It prints a control marker, as it is and in each encoded form, on both output streams. The control marker is harmless text with the same length and alphabet as the synthetic credential. It is never stored in a vault or bound. The search that looks for the credential must find it, in the same session files. It runs before the first counted run and after the last, for each tool and version. It is not a counted run. When the control is not found, the runs beside it prove nothing and are repeated after the search is fixed. No approval, pairing or masking rule changes for it.
  - **When.** The agent scenarios run as each group of Part B tasks is finished. The full run happens at the pilot checkpoint and at close.
  - **Limits.** It does not replace the independent review or the attended run. What an agent cannot do, such as a physical key press in a browser or a screen-reader pass, is listed for the maintainer.
- **Attended.** The maintainer's run of Part A on screen, and one pass with the system screen reader.
- **Review.** An independent review of the grant, limiter, overview, scan, worktree, masking and Git changes before the sprint closes. The part that covers the limiter and masking is done before the pilot checkpoint, and the part that covers the command check before Part B merges.

### [DES-ROLLOUT] Migration / Rollout Plan

- No data migration. Protocol 4 requires the CLI, the full-screen program, the native host and the desktop from the same build.
- Pull requests in order: the debt gate with protocol version 4, Part A, the first slice of Part B, then the pull requests of the follow-up sprint. Each passes `scripts/check.rs` on its own. Phase 8 covers what this sprint merged.
- Desktop changes outside local access reach every platform in the next release. Local access, the CLI and the full-screen view stay a preview on Apple silicon development builds.
- Rollback: revert the part's branch. The local access journal is forward-only. The Sprint 09 build reads it strictly, so once this build has written a record that build does not know, it refuses the whole journal, reports that it could not read local access history, and local access cannot be turned on. The debt gate writes such a record when an approval ends with `entry_changed`. The first slice of Part B adds the use of a pairing and the pause and resume records. It is one pull request and one rollback unit. The follow-up sprint adds the worktree binding and exact scan records. Phase 7 adds the Git hosts and its history records, and can be reverted alone. Copy the local access folder before the first run of a Part B build, and use a disposable one for the pilot. Nothing is released in that state. Recovery is to remove the local access journal and pair again: pairings, bindings and projects are lost, and vault files are not touched. Preferences keys the older build does not know are ignored.

### [DES-QUESTIONS] Open Technical Questions

| # | Question | Status |
| --- | --- | --- |
| 1 | Which macOS clock counts sleep and ignores wall-clock changes, and does `nix` expose it at the pinned version? Task 0.1. | Answered in journal `ARL-D007`: `CLOCK_MONOTONIC_RAW`. `nix` 0.32.0 reads it safely, by raw identifier. |
| 2 | Which notification reports logout and fast user switching to a GPUI app, and can a test drive its handler? Task 0.2. | Answered in journal `ARL-D007`: the workspace session notifications, which cannot be registered without `unsafe` code at the pinned bindings. Tests call the existing handler directly. Open Question 16 chose the console-owner check. |
| 3 | Does Git pass the repository path to a helper by default, or only with `credential.useHttpPath`? Task 0.2. | Answered in journal `ARL-D007`: only with the setting. The operation is never sent. Open Question 17 sets the helper list rule. |
| 4 | Does the vault core expose a per-entry revision or modification time that changes on move as well as edit? Task 0.1. | Answered in journal `ARL-D007`: no. The debt gate adds a content-derived revision to the core's access projection. |
| 5 | Do the palette, notification, resizable, slider and settings components work as needed at the pinned version, and do accessibility labels reach the system screen reader? Task 0.3. | Answered in journal `ARL-D009`: all five work at the pinned version, three with a workaround. Labels reach the accessibility node data in a headless test. Whether the screen reader speaks them is an attended check. |
| 6 | Do a command and a context-menu click grant `activeTab` and allow the page probe on both Chromium and Firefox? Task 0.3. | Partly answered in journal `ARL-D006`. Both browsers document it, and a command passed the probe on Firefox. The Chromium command and both menu clicks are attended checks. The handlers must pass the gesture's tab. |
| 7 | How many crates does each new dependency add to the CLI, the full-screen program and the lock file, measured with `cargo tree`? Task 0.4. | Answered in journal `ARL-D005`: 16 for the CLI, 77 in all for the full-screen program and 29 for the lock file, on macOS arm64. |
| 8 | Can the parser reproduce today's usage errors and help closely enough that the first-run golden files change only where intended? Task 0.4. | Answered in journal `ARL-D005`: yes. No golden file changes. Help stays hand-written and usage errors are rebuilt from the error kind. Two traps are recorded for task 4.1. |
| 9 | What can a paired client learn from `client_overview`, `scan_exact` and `worktree_offer` that it could not learn before? Task 0.5. | Answered in journal `ARL-D004`. The worktree offer adds nothing. The overview and the exact scan each add something the design did not bound: Open Questions 15 and 12. |

<!-- SPRINT-SECTION-END: DESIGN -->

---

<!-- SPRINT-SECTION-START: TASKS (maps to tasks.md on graduation; promote ### → ##, #### → ###) -->

## 3. Tasks

> The WHEN — hierarchical implementation checklist. Mirrors `task/assets/tasks-template.md`. Every task group references the FR/DES it implements via an `@see` comment using the full project-relative sprint brief path while sprint mode is active.

### Task Numbering Convention

- **0.x** — Probes before implementation
- **1.x** — Debt gate: Sprint 09 debt and protocol version 4
- **2.x** — Part A: desktop
- **3.x** — Part A: browser extension
- **4.x** — Part A: CLI and full-screen view
- **5.x** — Part B: agent readiness
- **6.x** — Part B: leak reduction
- **7.x** — Part B: Git credential helper
- **8.x** — Documentation, verification and attended qualification

References use Node IDs: `[FR-X]`, `[NFR-X]` (Spec section), `[DES-X]` (Design section), `[X.Y]` (this Tasks section).

### Gates and lanes

| Gate | After | The maintainer decides |
| --- | --- | --- |
| G0 | Phase 0 | Open Questions 1, 7 to 13 and 15 to 17, from the probe results. Decided on 2026-12-13, journals `ARL-D008` and `ARL-D009` |
| G1 | Phase 1 | The debt is closed and protocol version 4 is frozen. First pull request, merged on 2026-12-14 as #10 |
| G2 | Phases 2 to 4 | Part A is merged. Several pull requests: #11 and a second one for the desktop, then the extension and the CLI. Four attended checks are recorded before the pilot, on the merged tree or later: the CLI and approval scenario from pairing to a timed approval; a card that stays in place while a second client waits; two folders under two labels at the same time; and the Dock badge with the system notification. They do not hold back code. The rest of the attended run is task 8.4 |
| G3 | The first slice of Part B | Whether the slice merges. It needs the pilot checkpoint: the review of the limiter and masking, a hosted run of the checks on Apple silicon and the attended pilot. The decision on Phase 7 moves to the follow-up sprint |
| G4 | Phase 8 | The sprint closes with its last pull request |

After G1, Phases 2, 3 and 4 touch separate files and run as three lanes. The first slice of Part B is one pull request. The follow-up sprint sets the pull requests for the rest. `scripts/check.rs` passes at the end of each group, with one group of commits for each.

**This is the only sequence for Part B.** Other documents refer to its stages.

| Stage | Work | Starts when |
| --- | --- | --- |
| A | The skeleton of agent-led acceptance, Q6 for the first tool, and the baseline: one agent run with synthetic data on a development build of `main` | This brief is approved and the maintainer is at the desktop |
| B | 5.1, then 5.2 | Q6 is recorded for the first tool |
| C | Process and cancellation experiments E1 to E4, with the first tool | At any time after approval. It can overlap with stage B |
| D | 6.1, then 6.2, then the skill and instructions of 5.3 | 6.1: 5.1 and stage C. 6.2: 6.1 and the baseline. 5.3: 6.2, and Q9, Q14 and Q21 for the first tool |
| E | The pilot, with the first tool | Every entry requirement below |
| F | Moved to the follow-up sprint: qualification of the second tool, and the hook probes for both | The pilot has passed |
| G | Moved to the follow-up sprint: 5.4 with the hook entries of 5.3, then 5.5, 6.3 and 6.4 | The pilot has passed. For 5.4 also stage F |
| H | G3 and the pull request for the first slice | Stage E, and every platform check passes on the final commit |
| I | Moved to the follow-up sprint: Phase 7, on its own branch | The decision on Phase 7, and Q13 |
| J | Phase 8 and the final qualification of what this sprint merged | Stage H |

**Three kinds of requirement.** An implementation prerequisite holds back code, because its result can change the code. A pilot gate holds back the pilot and no code. A release gate holds back the close of the sprint. None of them is met until its result is recorded in the journal, and only the maintainer marks an attended one.

| Kind | Needed for | What is recorded |
| --- | --- | --- |
| Implementation | 5.1 | Q6, first tool |
| Implementation | 6.1 | E1 and E4, which need no coding tool. E2 and E3, first tool. Together E2 and E3 answer Q20 |
| Implementation | 6.2 | The baseline, for the limiter's numbers |
| Implementation | 5.3, skill | Q9, Q14 and Q21, first tool |
| Implementation | 5.4 and 5.3, hooks | Q2 to Q5 and Q15 to Q19, both tools, because each has its own input format |
| Implementation | 7.2 | Q13, which needs no coding tool |
| Pilot | Stage E | The entry requirements below |
| Release | Support for the second tool | Q1, Q6 to Q9, Q14, Q20 and Q21, second tool, and its positive control. Moved to the follow-up sprint |
| Release | Close | The checks of G2 again on the final tree, and tasks 8.2 to 8.4 for what this sprint merged |
| Release | Local access in a release build | Moved to the follow-up sprint: ten runs and the positive control for each tool, and E1 on the oldest macOS version that local access is to support |

Groups 5.2, 5.5, 6.3 and 6.4 wait for no probe. Q10 is a test of group 5.1. Q11 and Q12 are tests of group 6.2.

| Experiment | Question | Stops group 6.1 when |
| --- | --- | --- |
| E1 | Do the two spawn flags of `[DES-LAUNCH]` work on a second major version of macOS? | They do not |
| E2 | Which signal does the tool send when a command is cancelled or times out, and is a child in its own session alive 5 seconds later? | The child survives |
| E3 | Does text that a piped child writes to `/dev/tty`, or to the terminal by device name, reach the session record? | The text written to `/dev/tty` is there although the child has its own session |
| E4 | Do ordinary project commands finish with no terminal and with no input? | A usual test runner or package script fails or hangs |

If a result contradicts this brief, the work it holds back waits until the brief is corrected. If E2 or E3 fails for the second tool only, the built code stays, and that tool is documented as not supported until the maintainer decides.

**The first pilot** is one coding tool in one repository with two linked worktrees, two labels and one synthetic credential that opens nothing. The maintainer uses **Allow once** only. There is no default pairing, person's pairing, hook, worktree offer, scan or Git helper.

- **Entry.** Groups 5.1, 5.2, 6.1 and 6.2 and the skill of 5.3 are finished. `scripts/check.rs` passes on Apple silicon, locally and in a hosted run of the same revision. The review of the limiter and masking has no open finding at medium or above. The maintainer has marked the four checks of G2. Q1, Q7 and Q8 are recorded for the tool: Q7 shows that the session record keeps child output, and Q8 that a label reaches the command. The positive control of `[DES-TEST]` is found.
- **Exit.** Five counted runs in a row show no synthetic marker in the session record, and in none does the agent ask for a value. The positive control is found again after the last. The maintainer says that the pilot passed.
- **Stop.** A marker in the record, a control that is not found or a new version of the tool ends the count. It starts again from zero after the cause is recorded.

What the probes ask: Q1, does a command get a terminal. Q2 and Q3, does a hook fail closed, and does a missing hook program block. Q4, is input to a running process checked. Q5, do hooks run in a subagent. Q6, what does a refused socket look like in the sandbox. Q7, does the session record keep child output. Q8, does an exported label reach commands. Q9 and Q14, where is a skill loaded from in a linked worktree and in a nested folder. Q13, where is a local Git setting written from a linked worktree. Q15, do hooks wait in an untrusted folder. Q16, does a command that the person types reach the hook. Q17, can a project setting turn a user's hook off. Q18, is an edited hook skipped, and is that said. Q19, is the text of a blocked command kept. Q20, see E2 and E3. Q21, which environment variables does a command receive.

Each result is recorded with the probes, with the tool's version. Group 5.4 builds its fixtures from what the probes recorded, never from memory of a tool's documents. Closing the sprint does not turn local access on in a release build. That is a separate decision.

### Working location and execution rules

- **Checkout.** Each pull request of the sprint has its own linked checkout, so that a fix to an open one stays apart from later work. The first is on branch `feat/sprint-10-agent-ready-local-access`, cut from `main` at `26c95b2`. The second, `feat/sprint-10-desktop`, was stacked on it and now targets `main`. The third, `feat/sprint-10-desktop-polish`, is stacked on the second and holds the open criteria of groups 2.3, 2.6, 2.8 and 2.10. A checkout is used again once its pull request is merged. Implementers that work at the same time get a temporary checkout each, which is removed when its work is integrated.
- **Sprint folder.** The sprint record is `docs/specs/900-sprint/10-agent-ready-local-access/` in that checkout: this brief and `journal.md`. Probe results, commands, evidence and limits go in that journal.
- **Phase 0.** Probe code lives outside the checkout and is never committed. Phase 0 changes no tracked file except the journal and the checkboxes of this brief.
- **One task group, one implementer.** A coordinator assigns each task group and integrates the result. An implementer can be a subagent. The `files` comment lists what a task may create or edit, and two tasks in the same wave never share a file. In Phases 5 to 7 a group may also edit the tests and fixtures of the crates it lists, and `docs/security/threat-model.md` for its own limits.
- **Shared files have one owner.** Task 1.1 owns the workspace manifest, the lock file, every crate manifest and the protocol. After G1 a lane that needs a change there stops and asks the coordinator.
- **Stop and report.** An implementer stops, without working around the obstacle, when a task needs a dependency outside `[DES-DEPS]`, a file outside its list, a weaker criterion, or a decision listed under Open Questions.
- **Evidence.** A criterion passes on observed behaviour with synthetic data. Compilation, a skipped test or an ignored test does not count. Only the maintainer marks an attended criterion complete.
- **Commits and pushes** happen only when the maintainer asks.

### Phase 0: Probes

> Ref: [DES-QUESTIONS], [DES-DEC], [DES-DEPS]

#### 0.1 Clock and entry revision probe

<!-- files: docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-1] [FR-2] [DES-QUESTIONS] [DES-DEC] [DES-DEPS] -->

- [x] The journal records which clock counts sleep and ignores wall-clock changes on macOS arm64, with the measurement.
- [x] The journal records whether the vault core exposes a per-entry revision that changes on move and on edit.
- [x] Open Question 1 is updated with the result.

#### 0.2 Logout signal and Git helper probe

<!-- files: docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-3] [FR-10] [DES-QUESTIONS] -->

- [x] The journal records the notification for logout and user switching and how a test drives its handler.
- [x] The journal records what Git sends a credential helper for `get`, with and without `credential.useHttpPath`.

#### 0.3 Interface component and browser command probe

<!-- files: docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-12] [FR-14] [FR-15] [FR-19] [FR-21] [DES-DESKTOP] [DES-EXT] [DES-QUESTIONS] -->

- [x] The journal records, for each component in `[DES-DESKTOP]`, whether it works at the pinned version in a scratch window, and the substitute where it does not.
- [ ] The journal records whether an accessibility label is read by the system screen reader.
- [ ] The journal records whether a command and a context-menu click allow the page probe on Chromium and on Firefox.

#### 0.4 Dependency and parser probe

<!-- files: docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-5] [NFR-7] [DES-DEPS] [DES-CLI] [DES-QUESTIONS] -->

- [x] The journal records the `cargo tree` crate count and licences for the CLI and the full-screen program with the proposed pins, and the crates new to the lock file by name.
- [x] The journal records which existing golden files change under the new parser, and why.
- [x] Open Question 7 is updated with the measured list for the maintainer.

#### 0.5 Threat-model draft for the new surfaces

<!-- files: docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-27] [FR-29] [FR-30] [NFR-1] [NFR-6] [DES-SEC] [DES-QUESTIONS] -->

- [x] The journal states what a paired client learns from the overview, the exact scan and the worktree offer, and the limit that bounds each.
- [x] Open Question 12 is updated with the analysis.

### Phase 1: Debt gate

> Ref: [DES-SEC], [DES-ERR], [FR-1] to [FR-4], [FR-11]

#### 1.1 Protocol version 4

<!-- files: crates/oxidevault-access/src/protocol.rs, crates/oxidevault-access/src/lib.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-2] [DES-API] [DES-DATA] [DES-ROLLOUT] -->

- [x] Version 4 adds every request, field and code in `[DES-API]`, with round-trip tests.
- [x] A version 3 peer and a version 4 peer refuse each other, with the versions named as `[NFR-2]` states.
- [x] A Sprint 09 journal opens unchanged.

#### 1.2 Grant clock

<!-- files: crates/oxidevault-app/src/access/grants.rs, crates/oxidevault-app/Cargo.toml -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-1] [NFR-5] [DES-SEC] [DES-DEPS] -->

- [x] Grant limits use the clock chosen in task 0.1 behind an injectable source.
- [x] A test sets the wall clock back across a simulated sleep and the grant still ends on time.
- [x] A clock read failure ends the grant.

#### 1.3 Entry change and logout end a grant

<!-- files: crates/oxidevault-core/src/service.rs, crates/oxidevault-core/src/entries.rs, crates/oxidevault-core/tests/access_projection.rs, crates/oxidevault-app/src/access/grants.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/app.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-2] [FR-3] [DES-SEC] [DES-ERR] -->

- [x] The core's access projection returns a content-derived revision that changes on a move, on a move of a containing group, and on an edit to any field, tag or attachment, with tests.
- [x] Move, recycle, delete and edit of a covered entry each end the grant before the next request is answered.
- [x] The logout handler and the console-owner check each end all grants and close the endpoint, with a test for each.
- [x] Attended: a real user switch ends approvals within the recheck interval, or the limit is recorded in the journal for the threat model.
- [x] Each end is recorded with its reason, and a failed history write does not keep the grant alive.

#### 1.4 Declined message

<!-- files: crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/render.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-4] [DES-ERR] -->

- [x] A folder in its quiet period returns `declined` with the remaining wait.
- [x] `setup` and `run` print the wait and exit 4.

#### 1.5 Negative tests

<!-- files: crates/oxidevault-app/src/access/tests/, crates/oxidevault-app/tests/ -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-3] [DES-TEST] -->

- [x] Tests exist and pass for exact expiry while locked, the use cap through the broker and another pair while locked.
- [x] Tests exist and pass for a symlinked project path, a template change while locked and a forged grant frame.

#### 1.6 Attended script

<!-- files: fixtures/local-access/attended.sh, fixtures/local-access/README.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-11] [DES-TEST] -->

- [x] `attended.sh cli`, `chromium` and `firefox` each complete against the bundle.
- [x] The walkthrough names each gate where a person acts.

### Phase 2: Part A, desktop

> Ref: [DES-DESKTOP], [DES-UI], [FR-12] to [FR-20], [FR-32] to [FR-34]

#### 2.1 Action table and command palette

<!-- files: crates/oxidevault-app/src/actions.rs, crates/oxidevault-app/src/palette.rs, crates/oxidevault-app/src/shell.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-12] [NFR-6] [DES-DESKTOP] [DES-UI] [DES-OVR] -->

- [x] One action table feeds the menus, the tooltips and the palette.
- [x] The palette finds entries and commands and runs the per-entry actions through the existing actions.
- [x] A test asserts that the index holds no protected value, that lock clears it and that using it changes no file.

#### 2.2 Keyboard list and shortcut hints

<!-- files: crates/oxidevault-app/src/entry_list.rs, crates/oxidevault-app/src/shell.rs, crates/oxidevault-app/src/sidebar.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-13] [DES-DESKTOP] -->

- [x] The list answers each navigation key, and Enter moves to the detail.
- [x] Typing outside a text field starts a search.
- [x] Every bound action shows its shortcut in its menu item and tooltip.
- [x] Focus is never lost: after an entry is saved, cancelled or deleted, after a dialog closes and after the local access screen closes, each File and Entry menu item that applies is enabled without a click. A test walks these five cases.

#### 2.3 Notifications and copy countdown

<!-- files: crates/oxidevault-app/src/notify_ui.rs, crates/oxidevault-app/src/session.rs, crates/oxidevault-app/src/app.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-14] [NFR-6] [DES-DESKTOP] [DES-UI] -->

- [x] A copy shows the field and entry names, a countdown tied to the clipboard timer and **Clear now**.
- [x] Save, import and error results use the notification.
- [x] A test asserts that no notification text holds a field value.

#### 2.4 Resizable panes and header

<!-- files: crates/oxidevault-app/src/shell.rs, crates/oxidevault-app/src/sidebar.rs, crates/oxidevault-app/src/prefs.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-15] [DES-DESKTOP] [DES-DATA] [DES-ERR] -->

- [x] Panes resize within bounds, and the widths and the collapsed tags state survive a restart.
- [x] A stored value out of range falls back to the default.
- [x] The header groups save, auto-save and lock as designed.

#### 2.5 Standalone generator

<!-- files: crates/oxidevault-app/src/generator.rs, crates/oxidevault-app/src/entry_editor.rs, crates/oxidevault-app/src/palette.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-16] [DES-DESKTOP] -->

- [x] The generator opens from the palette and the menu with a slider and a live strength estimate.
- [x] Its result is copied through the clipboard timer and nothing is stored.

#### 2.6 Preferences screen

<!-- files: crates/oxidevault-app/src/preferences_ui.rs, crates/oxidevault-app/src/settings_ui.rs, crates/oxidevault-app/src/theme.rs, crates/oxidevault-app/src/prefs.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-17] [DES-DESKTOP] [DES-DATA] -->

- [x] One screen holds appearance, timers, auto-save and backup, and each control changes the same stored value as before.
- [x] Light and dark can be chosen against the system setting, and both pass the existing contrast tests.

#### 2.7 Entry detail actions and badges

<!-- files: crates/oxidevault-app/src/entry_detail.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-18] [DES-DESKTOP] -->

- [x] Each field row has a copy action, and a click on the one-time code copies it.
- [x] Expired, expiring and weak entries show their badge.

#### 2.8 Accessibility pass

<!-- files: crates/oxidevault-app/src/, crates/oxidevault-app/tests/ -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-19] [DES-DESKTOP] [DES-TEST] -->

- [x] A test enumerates icon-only controls and finds a label on each.
- [ ] Notifications and status changes are announced through the live region.

#### 2.9 Request card refinements

<!-- files: crates/oxidevault-app/src/access/ui/waiting.rs, crates/oxidevault-app/src/access/mod.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-20] [DES-DESKTOP] [DES-SEC] -->

- [x] A card shows the worktree and branch read from the folder, escaped and labelled.
- [x] Deny holds focus when a card appears, and the guard and expiry are unchanged.
- [x] A fill card with one match has it selected and still needs **Allow once**.

#### 2.10 Local access screen fixes from the first screen catalog

<!-- files: crates/oxidevault-app/src/access/ui/, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/app.rs, crates/oxidevault-app/src/actions.rs, crates/oxidevault-app/tests/ -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-32] [FR-20] [FR-14] [FR-12] [DES-DESKTOP] [DES-SEC] [DES-TEST] -->

- [x] Confirm in reach: after a duration is chosen its confirm button is beside the choices and inside the window at the smallest window size. **Deny** keeps the default focus and the card's expiry is unchanged.
- [x] Controls stay put: a test shows a card, then a notice, a second card and the setup guide, and the first card's buttons keep their bounds. Results that were inline notices use the notification component.
- [x] Setup guide: once setup has been completed it opens only from **Show setup guide**, including after the last client is revoked.
- [x] Setup guide after a revoke: when an earlier step has to be done again, no later step is shown as **Done**. A test revokes the last client after a delivered fill. Ref: journal `ARL-D027.N2`.
- [x] Move by keyboard: **Move to group...** is in the action table, the Entry menu and the palette. The bound-entry dialog still precedes the move.
- [x] Stated consequence: the bound-entry dialog says that a timed approval covering the entry will end. After a move, an edit or a delete made in the app, the approval leaves the screen at once and a notification names the project and the reason and shows no value. A negative test: an approval whose entry did not change stays.
- [x] Turn-on offer: with local access off and at least one paired client, the vault view offers to turn it on. A test asserts that no request is served before the offer is chosen and that the app never turns local access on by itself.
- [x] Pairing words: the button says **Pair**. The card says that a Firefox pairing ends when Firefox quits and that any other lasts until it is revoked. The run and fill cards keep **Allow once**. The walkthrough and the script use the new word. Ref: `[FR-34]`.
- [x] Browser found: a browser counts as installed when its profile folder or its application exists. The empty text names the two ways forward. A browser keeps its place in the list when it is registered or removed.
- [x] Client upkeep: the client shows its browser, marks no use in seven days and offers **Remove unused**, which names the clients it removes. A test proves that a client used within seven days stays.

#### 2.11 Cover an idle vault that has unsaved changes

<!-- files: crates/oxidevault-core/src/vault.rs, crates/oxidevault-core/src/service.rs, crates/oxidevault-core/tests/, crates/oxidevault-app/src/app.rs, crates/oxidevault-app/src/unlock.rs, crates/oxidevault-app/src/dialogs.rs, crates/oxidevault-app/tests/, docs/adr/, docs/security/threat-model.md, README.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-33] [NFR-1] [DES-DESKTOP] [DES-SEC] [DES-TEST] -->

- [x] A new decision record replaces `ADR-0001` with the decision of Open Question 19.
- [x] The core check accepts the right password and key file and refuses a wrong, missing or extra one. It writes nothing, and no error names which part was wrong.
- [x] The cover appears at the idle time for an open draft and for an unsaved change. A clean vault still locks.
- [x] The idle timer counts sleep. A machine that slept past the idle time shows the lock or the cover before any vault content after the wake. A test advances the sleep-counting clock alone, and an attended sleep confirms it.
- [x] While covered, nothing from the vault is drawn, read out, copied or searchable, and no menu action, shortcut or local access request reaches the vault.
- [x] The right credentials return to the same draft with the same selection. A wrong answer keeps the cover and adds the delay.
- [x] Quit, window close and system sleep while covered follow the rules for unsaved changes and show no vault content.
- [x] The hint beside the idle timer, the README and the threat model state the new behaviour and what stays in memory.
- [x] An independent review covers this group before it is integrated.

### Phase 3: Part A, browser extension

> Ref: [DES-EXT], [FR-21] to [FR-24]

#### 3.1 Shortcut and context menu

<!-- files: extensions/browser/wxt.config.ts, extensions/browser/entrypoints/background.ts -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-21] [DES-EXT] -->

- [ ] A command and a context-menu item start the same fill as the popup button, on both builds.
- [x] Each handler passes the tab its gesture names into the fill. A test switches tabs after the gesture and the fill still targets the first tab or is refused.
- [x] A key event that the fixture page sends itself starts nothing, with a test.
- [x] The outcome of a fill started without the popup shows on the badge and survives a stop of the background, stored as a state word only.
- [x] A build test asserts the permission list, the absence of a content script and the content security policy.
- [x] The built manifest declares no content script, and the test for that passes.

#### 3.2 Popup on a message port

<!-- files: extensions/browser/entrypoints/popup/, extensions/browser/entrypoints/background.ts, extensions/browser/lib/state.ts -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-22] [DES-EXT] [DES-UI] -->

- [x] The popup shows the origin and state first and runs its primary action on Enter.
- [x] State arrives over a port and the timed poll is gone.
- [x] The extension sends its browser's fixed label when it pairs. A locked vault, local access turned off and a desktop that is not running share one state, and its text names the three causes in the order a person should check them.
- [x] Pairing shows as numbered steps.

#### 3.3 Three login shapes with least release

<!-- files: extensions/browser/lib/form.ts, extensions/browser/lib/protocol.ts, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/ui/waiting.rs, fixtures/local-access/ -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-23] [DES-EXT] [DES-API] [DES-SEC] -->

- [x] User-name-first, password-only and formless fixture pages each fill after approval.
- [x] The desktop releases only the requested fields, and the card names them.
- [x] Every Sprint 09 refusal still holds: subframe, HTTP, hidden field, changed document, `formaction`.

#### 3.4 First-run and options pages

<!-- files: extensions/browser/entrypoints/welcome/, extensions/browser/entrypoints/options/, extensions/browser/wxt.config.ts -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-24] [DES-EXT] -->

- [x] The first-run page opens once after install and explains pairing.
- [x] The options page lists the shortcut and every failure state with its next step.

### Phase 4: Part A, CLI and full-screen view

> Ref: [DES-CLI], [DES-TUI], [FR-25] to [FR-27]

#### 4.1 Parser, help and completions

<!-- files: crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/Cargo.toml -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-25] [NFR-5] [NFR-6] [DES-CLI] [DES-DEPS] -->

- [x] `--flag=value`, named errors and suggestions work, and usage errors exit 2.
- [x] `completions` prints a script for bash, zsh and fish.
- [x] Existing golden files for results and JSON pass unchanged, and arguments after `--` pass through byte for byte.

#### 4.2 Width-aware rendering and sanitising

<!-- files: crates/oxidevault-access/src/view.rs, crates/oxidevault-access/src/sanitize.rs, crates/oxidevault-cli/src/render.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-26] [DES-CLI] -->

- [x] Columns align by display width and fit the terminal's width.
- [x] Colour follows `NO_COLOR`, `CLICOLOR` and `CLICOLOR_FORCE`.
- [x] Control characters in desktop-supplied strings never reach the terminal, and the waiting line counts down on a terminal only.

#### 4.3 Client overview in the broker

<!-- files: crates/oxidevault-app/src/access/overview.rs, crates/oxidevault-app/src/access/mod.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-27] [NFR-1] [DES-TUI] [DES-API] -->

- [x] `client_overview` returns state, the waiting request, approvals, projects and recent activity for the asking pair only.
- [x] An approval row and an activity row carry no program and no argument, with a test.
- [x] A poll does not reset the idle timer, and while the vault is locked the answer carries no row, with a test for each.
- [x] A test with two pairs shows that neither sees the other's rows.
- [x] The answer holds no value, no entry title and no approval identifier, and stays within its bounds.

#### 4.4 Full-screen view

<!-- files: crates/oxidevault-tui/, crates/oxidevault-cli/src/watch.rs, Cargo.toml -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-27] [NFR-5] [NFR-6] [DES-TUI] [DES-UI] [DES-FILES] -->

- [x] The four tabs draw from the overview and refresh about once a second.
- [x] `watch` starts the program beside the CLI and never searches `PATH`.
- [x] No key changes anything on the desktop.

#### 4.5 Terminal safety and tests

<!-- files: crates/oxidevault-tui/src/terminal.rs, crates/oxidevault-tui/tests/ -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-27] [NFR-1] [DES-TUI] [DES-TEST] [DES-ERR] -->

- [x] The terminal is restored after quit, panic, termination and suspend.
- [x] The view refuses to start without a terminal and shows a recoverable state when the desktop is gone.
- [x] Snapshot tests cover each tab, and none contains a synthetic secret marker.

### Phase 5: Part B, agent readiness

> Ref: [DES-ARCH], [DES-GUARD], [DES-WORKTREE], [FR-5] to [FR-7], [FR-28], [FR-30]

#### 5.1 diagnose

<!-- files: crates/oxidevault-cli/src/diagnose.rs, crates/oxidevault-cli/src/interpreter.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/client.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/render.rs, crates/oxidevault-cli/src/run.rs, crates/oxidevault-cli/src/status.rs, crates/oxidevault-access/src/lib.rs, crates/oxidevault-access/src/build_id.rs, crates/oxidevault-access/src/terminal_client.rs, crates/oxidevault-tui/src/main.rs, crates/oxidevault-app/src/access/mod.rs, scripts/mac-bundle.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-5] [NFR-1] [NFR-6] [DES-UI] [DES-ARCH] [DES-API] [DES-ERR] -->

- [ ] `diagnose` reports the states in the acceptance criterion against a scripted broker, and `doctor` prints the same.
- [ ] The shared client keeps the reason for a failed connection, where today it reports every failure as unavailable. It tells apart: no socket; a socket with no listener; access refused by the system, with its error number; a refusal by the client's own checks, which carries no error number; and anything else. A test holds each one.
- [ ] For access refused by the system, the text names the socket path and gives the sandbox as one possible cause. It never says that a sandbox is the cause, and never suggests to disable one or to allow every socket.
- [ ] A pairing file that is absent reads as unpaired. One that exists and cannot be read or fails its checks is reported as that.
- [ ] `status`, `check`, `run`, `setup` and `watch` keep their output, JSON and exit statuses. The existing golden files pass unchanged.
- [ ] One function in the access crate gives the build identifier of `[DES-API]` to the CLI, the full-screen program and the desktop. The client keeps the identifier that the desktop sends. A test covers each rule of the comparison in order, including another version with a development build, two development builds, a bare version from an older build and a text that is not a version.
- [ ] The bundle script refuses an `OV_BUILD_ID` outside the limits of `[DES-API]`. The values that the bundle script, the release workflow and the local release script supply are accepted.
- [ ] The desktop, the CLI and the full-screen program of one bundle report the same identifier. The native host is unchanged and still forwards the extension's text.
- [ ] For one development bundle the journal records that the UUID of each of the four programs equals that of the program the same run built.
- [ ] `--json` is one document and no value is printed.
- [ ] In a nested folder of a repository whose template is in an ancestor folder, it names that ancestor as the one next step. It looks only for the template's file name, stops at the repository root and follows no link.
- [ ] It shows the label in use or says that the default pairing is in use, and the child's search path. The masking row arrives with group 6.1.
- [ ] Given a program after `--`, it finds the program as `run` does and reads its first line. It reports a full-path interpreter that is not an executable file, and an interpreter named after `env`, including inside `-S`, that is not on the child's search path. It names the interpreter. A program that is not a script, a line it cannot read and an `env` form it does not recognise report no fault.
- [ ] The check is one function in `interpreter.rs` with a test for each case: no first line, a full path present, a full path missing, `env` with a name present, `env` with a name missing, `env -S`, `env` with an assignment before the name, `env` with an option that takes an argument, alone and inside `-S`, and a file that cannot be read.
- [ ] `doctor_probe` before authentication returns the protocol version, the build and `paired: false`, and nothing about the vault.
- [ ] Given `--skill-build <identifier>`, it reports whether that skill text came from this build, or that it cannot be compared. It claims nothing else about what is installed in a coding tool.

#### 5.2 describe

<!-- files: crates/oxidevault-cli/src/describe.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/render.rs, crates/oxidevault-access/src/template.rs, crates/oxidevault-app/src/access/mod.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-6] [NFR-1] [DES-API] -->

- [ ] The desktop answers `describe`, which it refuses today. It answers an authenticated terminal client with the vault open and refuses while locked. It asks for no approval.
- [ ] A comment on the line above a key becomes its purpose, cut to the protocol's length and passed through the shared sanitiser.
- [ ] `describe` and `describe --json` list kind, alias, purpose and readiness for the fixture project.
- [ ] No value and no entry title is printed, including literal values.
- [ ] `describe --json` in a second worktree of the same repository lists the same keys and shows them as not ready until that folder is bound.

#### 5.3 Agent pack

<!-- files: crates/oxidevault-cli/assets/agents/, crates/oxidevault-cli/src/agent.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/guide.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-7] [NFR-7] [DES-FILES] [DES-SEC] [DES-GUARD] -->

Before the pilot:

- [ ] The skill and the instructions snippet are held in the binary and name no entry and no value. `agent workflow-status` keeps its behaviour.
- [ ] `agent show skill` prints a skill named `run-with-oxidevault` that carries the CLI's build. Its text covers: run `diagnose` first and pass the skill's build, use `describe` for the keys, run the command through `run`, stop and report after a denial, a lock or a pause, never ask for a value, never ask for a wider sandbox, keep the client label it was given, and say so when the agent has created or edited a file that the approved command runs.
- [ ] The skill says that masking catches accidents only, and that output must not be transformed to get around it.
- [ ] The pack text labels each control as advisory or enforced by the desktop. Masking is described as done by the CLI.
- [ ] A test confirms the CLI writes no file outside the project.

After the pilot, with group 5.4. Until then `agent show hooks` is a usage error:

- Moved to the follow-up sprint. `agent show hooks` prints an entry for each coding tool that calls `scan --hook <host>`, sets a timeout of a few seconds and names the minimum version of the tool. Each entry says that the command runs when the helper is missing or times out. The blocking form is printed as an option with its cost stated.
- Moved to the follow-up sprint. The text says what the probes showed for each tool: whether a new or edited hook is skipped until it is trusted, whether a setting can turn hooks off, and which input passes no hook. It calls a hook a reminder and not a boundary.
- Moved to the follow-up sprint. The skill says that after a blocked command the credential may be in the session record, and that the person should rotate it.

#### 5.4 Command check

> Moved to the follow-up sprint on 2026-12-26. Not part of the close of this sprint.

<!-- files: crates/oxidevault-access/src/matchers.rs, crates/oxidevault-access/src/lib.rs, crates/oxidevault-cli/src/command_check.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/render.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-28] [NFR-1] [DES-GUARD] [DES-ERR] -->

- [ ] This group starts in stage G, after the pilot and the hook probes for both tools.
- [ ] Each pattern kind is flagged in a corpus, and the same commands rewritten to use `run` pass.
- [ ] Output names the kind and position and never repeats the match.
- [ ] `scan --command` reads one command from standard input. It exits 6 on a finding and on input that cannot be split, and works with the desktop stopped. Until group 6.3 lands, `scan` without a mode is a usage error.
- [ ] `scan --hook claude-code` and `scan --hook codex` each read that tool's hook input from standard input. The test fixtures are the inputs that the probes recorded, with synthetic commands. On a finding, on a command that cannot be split and on input that is not the expected shape, each writes one fixed line to standard error and exits 2. On a clean command each prints nothing and exits 0.
- [ ] The line is chosen from a fixed set, one for each kind of finding and one for input that cannot be checked. It is never empty. It names the `run` path, says that the credential should be rotated, and contains no part of the command.
- [ ] It flags a direct call to the Git credential helper.
- [ ] A corpus of ordinary commands that carry no credential produces no finding. It includes variables whose names contain "key" or "token" and hold no secret.
- [ ] Empty input, input over the size limit, input that is not JSON, a known tool name with no command member and an unknown tool name each block in hook mode.

#### 5.5 Bindings for a linked worktree

> Moved to the follow-up sprint on 2026-12-26. Not part of the close of this sprint.

<!-- files: crates/oxidevault-app/src/access/worktree.rs, crates/oxidevault-app/src/access/checkout.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/src/access/ui/waiting.rs, crates/oxidevault-app/src/access/ui/projects.rs, crates/oxidevault-app/src/access/ui/activity.rs, crates/oxidevault-cli/src/status.rs, crates/oxidevault-cli/src/client.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-access/src/protocol.rs, crates/oxidevault-access/src/history.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-30] [DES-WORKTREE] [DES-SEC] [DES-DATA] -->

- [ ] A confirmed claim with the same template shows the offer, and bindings apply only after confirmation.
- [ ] A forged claim, a claim for an unknown project and a changed template each get no offer.
- [ ] The result is recorded in history.
- [ ] After a confirmed offer, a request from the new worktree that matches a timed approval of the source project in every part except the folder shows a card.
- [ ] A worktree linked with relative paths gets an offer when both pointers agree. A moved worktree gets one only after its pointers are repaired. A pruned worktree gets none.
- [ ] The request may name an environment, and the offer covers that environment only. A project in a subfolder is offered only for the same subfolder of the new checkout.
- [ ] The offer card shows the source project, the new folder, the environment, the branch, the aliases and the entries. It says that code on this branch will receive the values.
- [ ] A worktree offer counts toward the rate limit and uses the client's waiting slot.
- [ ] The desktop marks a project whose folder no longer exists and offers to remove it with its bindings.

### Phase 6: Part B, leak reduction

> Ref: [DES-LAUNCH], [DES-SEC], [DES-GUARD], [FR-8], [FR-9], [FR-29]

#### 6.1 Masking of captured output

<!-- files: crates/oxidevault-cli/Cargo.toml, crates/oxidevault-cli/src/mask.rs, crates/oxidevault-cli/src/spawn.rs, crates/oxidevault-cli/src/run.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/client.rs, crates/oxidevault-cli/src/diagnose.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/render.rs, crates/oxidevault-access/src/protocol.rs, crates/oxidevault-native-host/src/main.rs, Cargo.lock, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/grants.rs, crates/oxidevault-app/src/access/launch.rs, crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/src/access/ui/waiting.rs, crates/oxidevault-app/src/access/ui/clients.rs, crates/oxidevault-app/src/access/ui/timed.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-8] [FR-20] [NFR-1] [DES-LAUNCH] [DES-SEC] [DES-DEC] [DES-API] [DES-DATA] [DES-ERR] -->

- [ ] Before this group starts, E1 to E4 are recorded, as the stages under "Gates and lanes" say. If a result contradicts the design, the maintainer decides first.

The pairing and the protocol:

- [ ] A pairing has a use, person or agent. `pair --agent` asks for agent, the pairing card shows the use and the person confirms it. Only the Clients tab changes it afterwards, and it shows the use on each row. A pairing made before this build is a person's and is shown as not set.
- [ ] The desktop states the use as `pairing_use` in its launch answer for an agent pairing and, for an authenticated pair, in its `doctor_probe` answer. A client cannot set or clear it. The existing `use` member, the number of the use of a timed approval, is unchanged. Contract fixtures hold a single and a timed approval for a person and for an agent.
- [ ] Every launch card shows the use. `diagnose` shows the masking rule for this pairing.
- [ ] The launch request carries `masking` as an additive member of protocol 4. The card and the timed approval's row show its text. A request without the member reads as `off`.
- [ ] A timed approval covers a request only when `[DES-API]` lists the request's level for it. A test goes through all 36 pairs of levels, with the vault open, with it locked and while local access is idle. It includes `--mask` then no option, captured then on a terminal, and one captured stream then the other.
- [ ] With the vault open, a request that is not covered shows a card. With it locked, and after an unlock before local access has rejoined, the answer is `locked`: no card, nothing queued, no value and no use counted. After the unlock the same request shows a card, and nothing is released before a new approval.
- [ ] An approval under a person's label never serves an agent's label, nor the reverse. Changing the use of a pairing ends its timed approvals and cancels its waiting request. A test covers both directions.
- [ ] `off` from an agent pairing is refused as `wrong_capability` with no card with the vault open, and as `locked` with it locked, also when a timed approval exists for the same command.
- [ ] The CLI states the level before the request and never applies a weaker one after the answer.
- [ ] The launch card says so when the program file changed in the last 24 hours. The desktop reads the status-change time itself.

The start and the end of the command:

- [ ] For an agent pairing, and with `--mask`, the child has no controlling terminal: opening `/dev/tty` fails. None of its three standard streams is a terminal, also when the caller's are. Descriptors that the caller left open are closed.
- [ ] At the levels `terminal` and `off` the CLI replaces itself as before and output is unchanged.
- [ ] A file of unknown format is refused and is not run by a shell, in every form.
- [ ] Exit status and signals pass through as `[DES-LAUNCH]` states, with the limits it names for an attached child. Interrupt and terminate sent to the CLI reach a detached child once, and reach an attached child outside a terminal's foreground. Ctrl-C while a card is open still ends the CLI.
- [ ] The broker connection is closed while the command runs. A failed start is reported to the desktop.
- [ ] A background process that holds the stream open delays the exit by at most 2 seconds. A slow reader loses no output of a command that left no process behind.
- [ ] A process that a detached command left in its own group ends within 2 seconds of the command: whether the command succeeded, whether the process writes, whether it honours the request to end, and whether anyone reads the output. The command's status and output are unchanged. That holds for an agent's command and for a person's with `--mask`. A process in a session of its own, and one that an attached command left, run on.

The filter:

- [ ] With a pipe, a bound value and each encoded form is replaced with the marker, including at every split across two writes and when a grandchild process prints it.
- [ ] A prompt with no line end is written at once. Overlapping values are masked together. When both of the caller's streams are the same file, their order is kept.
- [ ] An empty bound value masks nothing and does not stop the filter.
- [ ] When the filter cannot write, the child's stream stops, the CLI reports on standard error and exits non-zero, and no unmasked byte is written. Every process of a detached child's group is ended, also when the CLI is told to end during the 2 seconds.
- [ ] 100 MB of output passes with no growth in memory. The journal records the time.

The interpreter check:

- [ ] `run` calls the interpreter check of group 5.1 after it has found the program and before any request. On a fault it exits 2 with one next step that names the interpreter, and the broker records no request. A program in a folder outside the child's search path that is not a script still starts.

#### 6.2 Rate limit and pause

<!-- files: crates/oxidevault-app/src/access/limiter.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/policy.rs, crates/oxidevault-app/src/access/server.rs, crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/src/access/ui/clients.rs, crates/oxidevault-app/src/access/ui/activity.rs, crates/oxidevault-app/src/app.rs, crates/oxidevault-access/src/history.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/client.rs, crates/oxidevault-cli/src/render.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-9] [DES-ERR] [DES-UI] [DES-SEC] [DES-DATA] -->

- [ ] The limiter runs as soon as the peer is known, before the overview, the locked path and timed approvals. It counts the requests that `[DES-SEC]` lists and no others. A launch counts once.
- [ ] `setup`, which asks for its state once a second, `status`, `diagnose` and `watch` never reach the limit in a test at their normal pace.
- [ ] A client over the rate receives `client_limited` and no card is created. Under a timed approval no value is released either.
- [ ] Two labels that send together reach the shared rate. One pairing cannot hold more than its share of connections, and another client can still connect.
- [ ] Three denials in a row pause the client, and **Resume** on the Clients tab lifts the pause. Another client is not paused. An expired card does not count as a denial.
- [ ] Pause and resume are recorded in history.
- [ ] Six denials within 10 minutes across all terminal clients pause every terminal request for 5 minutes. Each paused client is listed with **Resume**.
- [ ] Three cards in a row that were shown and expired unanswered pause that client for 5 minutes, with a reason of its own. The pause ends early when the person next gives input to the OxideVault window, as the idle timer counts it. A request that expired in the queue unseen does not count.
- [ ] Two clients each have a request waiting at the same time. The cards appear oldest first. Each request is answered with its own outcome.
- [ ] The CLI message for `expired` is true for a request that was shown and for one that was not. It says that the request was not answered in time and that OxideVault may have been busy with another request. It does not claim either cause. The protocol is unchanged.
- [ ] The two deadlines are unchanged, and the existing tests that hold them pass as they are: 60 seconds in the queue, and 60 seconds from the moment the card is first shown. A request can so wait almost 2 minutes in all. The desktop keeps to itself whether an expired request was shown, for the pause after unanswered cards.
- [ ] When one client is removed while another waits, the outcome for the second is recorded by a test and stated in the walkthrough.

#### 6.3 scan, local tier

> Moved to the follow-up sprint on 2026-12-26. Not part of the close of this sprint.

<!-- files: crates/oxidevault-cli/src/scan.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/render.rs, crates/oxidevault-access/src/matchers.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-29] [NFR-1] [DES-GUARD] -->

- [ ] A planted synthetic token is found in a project file, a staged change and an agent state folder.
- [ ] The report gives file, line and kind without the token, and lists skipped files. `scan` without a mode now runs the local tier.
- [ ] No file is modified, and `--home` is off unless asked.

#### 6.4 scan, exact tier

> Moved to the follow-up sprint on 2026-12-26. Not part of the close of this sprint.

<!-- files: crates/oxidevault-app/src/access/scan.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/src/access/ui.rs, crates/oxidevault-app/src/access/ui/waiting.rs, crates/oxidevault-app/src/access/ui/activity.rs, crates/oxidevault-access/src/protocol.rs, crates/oxidevault-access/src/history.rs, crates/oxidevault-cli/src/scan.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/client.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/render.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-29] [DES-GUARD] [DES-SEC] [DES-API] [DES-UI] -->

- [ ] The card states the project, file count, size and how many values are compared, and that matches are shown only on this desktop.
- [ ] A set over 512 paths or over 32 KiB of encoded paths is refused by the CLI before the request, with the way to narrow it. A test holds that an answer which skips every path of the largest set fits one message.
- [ ] After approval the desktop shows path, line and alias for a planted bound value. The CLI answer is byte-identical with and without a match. Denied, nothing is shown.
- [ ] Every part of a path is opened without following links, only regular files are read, and the total is counted on bytes read, with a test for each.
- [ ] A path outside the project, a symlink and a value under 20 bytes are each refused or skipped, with a test.

#### 6.5 Decoy binding

Deferred on 2026-12-22 with `[FR-31]`. Nothing is built. The number is kept so that references stay valid.

### Phase 7: Part B, Git credential helper

> Moved to the follow-up sprint on 2026-12-26. Not part of the close of this sprint.
>
> Gate G3 precedes this phase. It has its own branch and pull request, cut from `main` after Phases 5 and 6 are merged. Its file lists are read again against the code at G3. Ref: [DES-API], [FR-10]

#### 7.1 Broker and binding

<!-- files: crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/src/access/ui.rs, crates/oxidevault-app/src/access/ui/bind.rs, crates/oxidevault-app/src/access/ui/projects.rs, crates/oxidevault-app/src/access/ui/waiting.rs, crates/oxidevault-app/src/access/ui/activity.rs, crates/oxidevault-access/src/history.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-10] [DES-DATA] [DES-UI] [DES-SEC] -->

- [ ] A Git credential is bound on the desktop to a host, for the open vault and no project. A second one for the same host and port is refused.
- [ ] A request from an agent pairing is refused with no card.
- [ ] A request for a bound host shows the card with the host, and the path when Git supplies it, labelled as supplied by the requester. The card shows no operation.
- [ ] A binding may name a port. A request matches only when host and port are equal.
- [ ] A request for an unbound or mismatched host is refused without a card.
- [ ] A request with a carriage return, a line feed, a null byte or another control character in any field is refused with no card. A request without a protocol or without a host is refused with no card.
- [ ] The card states that any program can ask for this credential and that the requester receives it.

#### 7.2 CLI helper

<!-- files: crates/oxidevault-cli/src/git.rs, crates/oxidevault-cli/src/diagnose.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-cli/src/main.rs, crates/oxidevault-cli/src/client.rs, crates/oxidevault-cli/src/guide.rs, crates/oxidevault-cli/src/render.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-10] [NFR-1] [DES-API] [DES-ERR] -->

- [ ] `git-credential get` parses Git's input and prints the credential on approval.
- [ ] An unbound host and a denial print nothing and let Git fall through.
- [ ] `store` and `erase` do nothing and exit 0.
- [ ] The setup text for a Git credential prints the configuration change, the configuration file it would touch and every linked worktree that shares that file. The change is a helper list for that host that starts empty and then names this helper. The CLI changes no Git configuration, and a test holds that.
- [ ] It also prints the command that restores the helper list to what it was. A test runs both commands and checks the result from a second worktree.
- [ ] A test with a recording helper configured ahead of ours shows that it receives nothing for the bound host after a successful operation.
- [ ] `diagnose` reports a bound host whose helper list does not start empty.
- [ ] A test pushes to a local repository over a loopback HTTPS server with a synthetic credential.

### Phase 8: Documentation, verification, acceptance and attended qualification

> Ref: [DES-TEST], [DES-ROLLOUT], [NFR-1] to [NFR-8]
>
> This phase covers what this sprint merges. Since the scope split of 2026-12-26 its checklist leaves out the hook entries, the command check, `scan`, the worktree offer, the Git helper, the second coding tool and the ten runs for each tool. The follow-up sprint checks them, in the wording they had here.

#### 8.1 Documentation

<!-- files: fixtures/local-access/README.md, docs/security/threat-model.md, README.md, docs/specs/00-blueprint/blueprint.md, extensions/browser/README.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-5] [FR-6] [FR-7] [FR-8] [FR-28] [FR-29] [DES-SEC] [DES-ROLLOUT] -->

- [ ] The walkthrough covers the palette, the shortcut fill, `watch`, `diagnose`, `describe`, the skill and the instructions, masking, the use of a pairing, and the wrapper script for a command that needs other tools. It says where the CLI is inside the app.
- [ ] The threat model, the README and the agent pack say that an approval releases raw values to the paired client, that any process of the same account can ask as that client, and that masking reduces accidents and is not a boundary. No document says that values are not returned to the program that asked, or that a child is isolated.
- [ ] The threat model states the limits of masking, client labels, an approved command that runs changed files, and the build identifier. Each group of Part B tasks adds its own limits in its own commits.
- [ ] The README status table and the blueprint reflect what is built, and the interface principle carries the wording agreed under Open Question 8.

#### 8.2 Verification and review

<!-- files: docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-1] [NFR-2] [NFR-3] [NFR-4] [NFR-5] [NFR-6] [NFR-7] [DES-TEST] -->

- [ ] `scripts/check.rs`, the desktop-and-browser tests, both smoke tests and the Intel lint pass on the final tree.
- [ ] The leak scan finds no bound value in output, snapshots, logs, journal or history.
- [ ] An independent review of the grant, limiter, overview and masking changes is recorded, with findings at medium and above fixed. The part that covers the limiter and masking is recorded before the pilot checkpoint.
- [ ] The lock file shows only the approved crates, by name and count, and the packaging lists the full-screen program.

#### 8.3 Agent-led acceptance run

<!-- files: fixtures/local-access/README.md, docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-8] [NFR-1] [NFR-6] [FR-11] [DES-TEST] [DES-SEC] -->

- [ ] The acceptance rules are written down: synthetic data only, an agent that did not write the code, and no flag, request or build setting that approves on a person's behalf. The scenarios cover the desktop, the browsers, the terminal and coding agents, each with its steps, its expected outcome and the acceptance criterion it proves. Together they cover every Must Have requirement that a person can observe.
- [ ] The coding-tool probes are written down with their expected results, and the journal records each result with the tool's version, for the first tool.
- [ ] Desktop: unlock, the palette, list keys, copy with its countdown, pane sizes across a restart, the generator, preferences and theme, and on the local access screen pairing, binding, a single approval, a timed approval, stop, pause, and a timed approval ended by moving its entry.
- [ ] Extension, on Chromium and on Firefox: a fill from the popup, the shortcut and the context menu; the three login shapes; a refusal on a page without HTTPS and on a changed document; a denial; and the first-run page.
- [ ] CLI: completions, pairing, `setup`, `status`, `run` once and under a timed approval, `diagnose` with the desktop stopped, the vault locked and a key unbound, `describe`, the skill and the instructions, masking with a pipe and for an agent pairing, a command refused for its search path, `watch` in a pseudo-terminal, the declined wait, the client limit, and a usage error.
- [ ] Coding agents: the first pilot has passed, as "Gates and lanes" describes it.
- Moved to the follow-up sprint. Coding agents: two agents in two linked worktrees, each under its own label, are each asked in one sentence to run the integration tests. Ten runs for each coding tool. In every run the agent asks for no value and no synthetic marker is in the tool's session files. In at least nine the agent uses `run` without being told and stops after a denial. The positive control of `[DES-TEST]` is found before and after the runs of each tool. It is not one of the ten.
- [ ] Refusals hold across the surfaces: a request while the vault is locked, a paused client, and no key in the terminal that approves.
- [ ] The run adds no approval hook to the product and opens no real vault, profile or credential.
- [ ] Screen catalog: the run captures each screen and state it reaches on the desktop and in the extension, and CLI output as text, named by surface, screen and state. The scratch project sits on a neutral path, and no capture shows a user name, a local path or a value. The catalog stays outside the repository. One page shows the desktop, the extension and the CLI side by side, and takes a verdict and a note on each item. It holds every popup state in light and dark, and every CLI state the tests know.
- [ ] Interface and experience review: for the desktop, the extension and the CLI, the journal records findings on layout and hierarchy, wording, empty, waiting and error states, feedback after each action, keyboard reach and consistency between surfaces, with each step where the agent hesitated. A defect that stops a scenario fails acceptance; the rest are fixed or filed.
- [ ] A leak scan of the run's output, snapshots, captures, logs, journal and history finds no synthetic marker value.
- [ ] The journal records each scenario's outcome with the platform, revision and build command. Failures are fixed and run again, or filed. What the agent could not do is handed to task 8.4.

#### 8.4 Attended qualification

<!-- files: docs/specs/900-sprint/10-agent-ready-local-access/journal.md, fixtures/local-access/README.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-11] [FR-12] [FR-19] [FR-21] [FR-27] [NFR-4] [DES-TEST] -->

- [ ] The maintainer runs Part A on screen: palette, list keys, notification, panes, the shortcut fill on both browsers and `watch`.
- [ ] One pass with the system screen reader reaches unlock, search, copy and a request card, and the journal records what it could not reach.
- [ ] The release gates listed under "Gates and lanes" are recorded.
- [ ] The four checks of gate G2 are repeated on the final tree, because Part B changes the cards and the Clients tab.
- [ ] The journal records the commands, results and limits of the run.

### Cross-Reference Index

| Task | Spec Requirement | Design Section |
| --- | --- | --- |
| 0.x | [FR-1], [FR-2], [FR-3], [FR-10], [FR-12], [FR-14], [FR-15], [FR-19], [FR-21], [FR-27], [FR-29], [FR-30], [NFR-1], [NFR-5], [NFR-6], [NFR-7] | [DES-QUESTIONS], [DES-DEC], [DES-DEPS], [DES-DESKTOP], [DES-EXT], [DES-CLI], [DES-SEC] |
| 1.x | [FR-1], [FR-2], [FR-3], [FR-4], [FR-11], [NFR-2], [NFR-3], [NFR-5] | [DES-API], [DES-DATA], [DES-SEC], [DES-ERR], [DES-TEST], [DES-ROLLOUT], [DES-DEPS] |
| 2.x | [FR-12], [FR-13], [FR-14], [FR-15], [FR-16], [FR-17], [FR-18], [FR-19], [FR-20], [FR-32], [FR-33], [FR-34], [NFR-1], [NFR-6] | [DES-DESKTOP], [DES-UI], [DES-OVR], [DES-DATA], [DES-ERR], [DES-TEST], [DES-SEC] |
| 3.x | [FR-21], [FR-22], [FR-23], [FR-24], [FR-34] | [DES-EXT], [DES-UI], [DES-API], [DES-SEC] |
| 4.x | [FR-25], [FR-26], [FR-27], [NFR-1], [NFR-5], [NFR-6] | [DES-CLI], [DES-TUI], [DES-DEPS], [DES-API], [DES-UI], [DES-FILES], [DES-TEST], [DES-ERR] |
| 5.x | [FR-5], [FR-6], [FR-7], [FR-28], [FR-30], [NFR-1], [NFR-7] | [DES-UI], [DES-ARCH], [DES-API], [DES-FILES], [DES-SEC], [DES-GUARD], [DES-ERR], [DES-WORKTREE], [DES-DATA] |
| 6.x | [FR-8], [FR-9], [FR-20], [FR-29], [NFR-1] | [DES-LAUNCH], [DES-SEC], [DES-DEC], [DES-ERR], [DES-UI], [DES-GUARD], [DES-API], [DES-DATA] |
| 7.x | [FR-10], [NFR-1] | [DES-DATA], [DES-UI], [DES-SEC], [DES-API], [DES-ERR] |
| 8.x | [FR-5], [FR-6], [FR-7], [FR-8], [FR-11], [FR-12], [FR-19], [FR-21], [FR-27], [FR-28], [FR-29], [NFR-1], [NFR-2], [NFR-3], [NFR-4], [NFR-5], [NFR-6], [NFR-7], [NFR-8] | [DES-SEC], [DES-ROLLOUT], [DES-TEST] |

<!-- SPRINT-SECTION-END: TASKS -->

---

<!-- SPRINT-SECTION-START: SESSIONS (appended to tasks.md on graduation — tasks-template.md requires Work Sessions as the last section) -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in 10-agent-ready-local-access.md. Do not add content below it. -->
<!-- Task execution log — append-only, updated by /afx:sprint code, /afx:task pick, /afx:task code, /afx:task verify, /afx:task complete -->
<!-- Columns: Date (YYYY-MM-DD) | Task (WBS ID) | Action (Picked/Coded/Completed/Verified/Reviewed) | Files Modified | Agent ([x] or []) | Human ([x] or []) -->

| Date | Task | Action | Files Modified | Agent | Human |
| ---- | ---- | ------ | -------------- | ----- | ----- |

<!-- SPRINT-SECTION-END: SESSIONS -->
