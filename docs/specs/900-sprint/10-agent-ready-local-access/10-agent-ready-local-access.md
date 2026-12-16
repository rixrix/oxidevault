---
afx: true
type: SPRINT
status: Approved
owner: "@rixrix"
version: "2.13"
created_at: "2026-12-12T13:19:37.000Z"
updated_at: "2026-12-16T08:37:00.000Z"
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
| FR-20 | A request card shows the worktree and branch of the project folder, labelled as read from the folder. Deny holds keyboard focus when a card appears. A fill card with one matching login has it selected, and still needs **Allow once**. | Should Have |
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
| FR-5 | `oxidevault-cli doctor` reports, without contacting any network host and without printing a value: whether the desktop is reachable, whether the endpoint is blocked by a sandbox, protocol version match, whether this CLI is the build the desktop shipped with, pairing state, vault state, project state and template readiness. Each failed item names one next step. A blocked endpoint names the path to allow. `--json` prints one document. | Must Have |
| FR-6 | `oxidevault-cli describe` prints, for the project and environment, each key of the project's template, whether it is literal or vault-backed, its alias, an optional purpose taken from a comment in the template, and readiness. It prints no value and nothing about the vault beyond those keys. `--json` prints one document. | Must Have |
| FR-7 | The CLI carries an agent pack inside its own binary: a skill, an instructions snippet and command-hook examples for coding agents. `oxidevault-cli agent show <kind>` prints one of them. The CLI writes nothing into a tool's configuration. | Must Have |
| FR-28 | `oxidevault-cli guard` reads a command line from standard input and reports whether it carries a credential inline: an authorisation header, a URL with a password, a secret assigned to a variable, a password flag or a token of a known shape. It contacts nothing, never repeats the matched text, and names the `run` path as the next step. `--json` prints one document. | Must Have |
| FR-30 | When a folder is a linked worktree of a project the vault already serves, `setup` offers that project's bindings for it. The desktop checks the link in both directions, requires the same template, and applies nothing until the person confirms. | Should Have |

Part B, leak reduction:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-8 | When the standard output or standard error of `run` is not a terminal, each bound value is replaced with a fixed marker in that stream before it is written, including its base64, hexadecimal, percent-encoded and JSON-escaped forms. When both are terminals, behaviour is unchanged. `--no-redact` turns it off and is shown on the request card. | Should Have |
| FR-9 | The desktop limits each client to a stated number of requests per minute and pauses a client for a stated time after repeated denials. A limited or paused client receives a distinct code and the time to wait. The person can lift a pause from the Clients tab. | Must Have |
| FR-29 | `oxidevault-cli scan` reports files that carry a credential, and changes nothing. Its local tier applies the `guard` patterns to project files, staged changes and agent state folders. Its exact tier asks the desktop, after an approval, to compare project files with bound values. The desktop shows the file, line and alias of each match. The CLI is told only which files were examined and skipped, and its answer is the same whether or not a value matched. | Should Have |
| FR-31 | A binding can be marked as a decoy. It never releases a value. A request that names it pauses the client and raises a desktop alert. | Could Have |

Part B, Git:

| ID | Requirement | Priority |
| --- | --- | --- |
| FR-10 | `oxidevault-cli git-credential` implements the Git credential helper `get` action. The desktop shows the host, and the repository path when Git supplies it, and states that the requester receives the credential. On approval the credential goes to Git. Setup configures Git so that no other credential helper is asked to store it for the bound host, and `doctor` checks that configuration. `store` and `erase` do nothing. A binding of use **Git credential** names the host it serves. | Should Have |

#### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| NFR-1 | Confidentiality | No bound value appears in CLI output of `doctor`, `describe`, `agent`, `guard`, `scan`, `status` or `watch`, in logs, in the journal, or in history. Redaction never writes a value to disk. |
| NFR-2 | Compatibility | Existing pairings, projects, bindings and the journal file open without migration. A client and desktop of different protocol versions refuse each other. The message names both versions when the desktop is at version 4 or later. Against an older desktop the client names its own version and says that the desktop is older. |
| NFR-3 | Evidence | Every Must Have requirement that changes release behaviour has a failing-then-passing test and a failure or recovery case. The six negative tests listed in the acceptance criteria exist and pass. |
| NFR-4 | Platform | Local access, the CLI and the full-screen view are qualified on macOS arm64 development builds and gated off elsewhere. Desktop changes outside local access build and pass on every platform CI covers. The workspace lints clean for `x86_64-apple-darwin` with warnings as errors. |
| NFR-5 | Supply chain | New crates are limited to the list in `[DES-DEPS]`, each pinned to an exact version and approved by the maintainer at gate G0. No npm package is added. The program that performs `run` gains no terminal-interface crate. |
| NFR-6 | Interface safety | No new surface shows, copies or stores a field value. The palette, the notification, the popup and the full-screen view carry names and states only. Non-interactive CLI output and every JSON document stay byte-stable for existing commands. |
| NFR-7 | Distribution | The CLI, the full-screen view and the agent pack ship only inside the desktop bundle and the release archives. No package-registry wrapper is published. |
| NFR-8 | Acceptance | Before the maintainer's attended run, an agent completes an end-to-end acceptance run of the desktop, the browser extension and the CLI against the built bundle, as a person would use them and with synthetic data only. It judges the interface and the experience of each surface as well as what each surface permits, from a catalog of the screens and states it captures. It adds no approval hook to the product, and its evidence is recorded. |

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

- [ ] `[FR-5]` `doctor` reports each of these states correctly in a test: desktop not running, endpoint blocked, version mismatch, a CLI build that differs from the desktop's, unpaired, vault locked, project not added, alias unbound, all ready. Its JSON parses as one document. It prints no value.
- [ ] `[FR-6]` `describe --json` for the fixture project lists three vault-backed keys and one literal key, with purposes read from template comments, and contains no value and no entry title.
- [ ] `[FR-7]` `agent show skill`, `agent show instructions` and `agent show hooks` print text held in the binary. The text names no vault entry and contains no value. A test confirms the CLI opens no file outside the project for writing.
- [ ] `[FR-28]` `guard` flags each pattern kind in a test corpus and passes the same commands rewritten to use `run`. Its output never contains the matched text. It works with the desktop stopped.
- [ ] `[FR-30]` In a linked worktree of a bound fixture repository, `setup` shows the offer and applies the bindings only after confirmation. A folder whose link is not confirmed from the bound project's side gets no offer. A changed template gets no offer.
- [ ] `[FR-8]` With output piped, a child that prints a bound value produces the marker and not the value, including when the value is split across two writes and in each encoded form. With a terminal, output is unchanged. `--no-redact` appears on the request card.
- [ ] `[FR-9]` A client that exceeds the rate receives `client_limited` with a wait. A client denied three times in a row receives `cooling_down`. Neither creates a card. Lifting the pause from the Clients tab restores requests.
- [ ] `[FR-29]` The local tier finds a planted synthetic token in a project file, a staged change and an agent state folder, and reports file and line without the token. The exact tier shows a card, and after approval the desktop shows the file, line and alias of a planted bound value. The CLI output names the files examined and skipped and is byte-identical with and without a match. Denied, nothing is shown. No file is modified.
- [ ] `[FR-31]` A request that names a decoy alias releases nothing, pauses the client and shows the alert. The pause appears in history.
- [ ] `[FR-10]` `git-credential get` for a bound host shows a card with host and path and returns the credential on approval. An unbound host returns nothing and exits so that Git falls through. Deny returns nothing. After a successful operation a recording helper configured ahead of ours has received nothing for the bound host. The value appears in no CLI diagnostic output.

Across the sprint:

- [ ] `[NFR-1]` A leak scan of CLI output, full-screen snapshots, logs, journal and history across the new tests finds no bound value.
- [ ] `[NFR-2]` A journal written by the Sprint 09 build opens in the Sprint 10 build with pairings and bindings intact. A version mismatch is refused in both directions. A version 4 desktop's refusal carries its own version, and the client's message names both. Against a version 3 desktop the client names its own version and says that the desktop is older.
- [ ] `[NFR-3]` The six negative tests pass: exact expiry while locked, the use cap through the broker, another pair while locked, a symlinked project path, a template change while locked, and a forged grant frame.
- [ ] `[NFR-4]` `scripts/check.rs` passes on macOS arm64, the Intel lint passes, and platform CI builds the desktop on Linux and Windows.
- [ ] `[NFR-5]` `Cargo.lock` gains only the packages recorded by name in journal `ARL-D005`, and `THIRD_PARTY_NOTICES.txt` lists each of them. `package-lock.json` gains none. The dependency tree of the CLI program holds no terminal-interface crate.
- [ ] `[NFR-6]` A test over every new surface finds no field value in rendered text or stored state.
- [ ] `[NFR-7]` The release packaging lists the full-screen program beside the CLI, and the repository holds no registry publishing configuration for either.
- [ ] `[NFR-8]` The journal records an agent-led acceptance run on the final tree: every scenario of the acceptance list for the desktop, both browsers and the CLI, each with its observed outcome, a catalog of the screens and states the run reached, an interface and experience review of each surface, and a leak scan of what the run produced. Every failure and every blocking interface defect is fixed and run again, or filed with a reason.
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
- A guarantee that redaction, `guard` or `scan` stops a determined program. Each reduces mistakes and says what it does not cover.
- Git credential `store` and `erase`. OxideVault never writes a credential that Git hands it.

### Open Questions

| # | Question | Status | Blocking | Resolution |
| --- | --- | --- | --- | --- |
| 1 | Which clock does `[FR-1]` use? Proposed: a sleep-counting monotonic clock through the `time` feature of `nix`, which is already in the tree. | Resolved | No | Resolved on 2026-12-13. `CLOCK_MONOTONIC_RAW`, read through the safe `clock_gettime` of `nix` under its `time` feature. A failed read ends the approval. Journal `ARL-D007`. |
| 2 | `[FR-8]` reverses the Sprint 09 non-goal "no output scrubbing". Accept it? | Resolved | No | Resolved on 2026-12-13 as proposed: accepted as best-effort, default on for piped output, with stated limits in the threat model. |
| 3 | Redaction keeps the CLI as the parent of the child when output is piped, where today it replaces itself. Accept the two launch modes? | Resolved | No | Resolved on 2026-12-13 as proposed: accepted. Terminal runs keep today's behaviour. |
| 4 | Limits for `[FR-9]`. Proposed: 30 requests a minute per client, a 5-minute pause after 3 denials in a row. | Resolved | No | Resolved on 2026-12-13 as proposed: 30 requests a minute per client, and a 5-minute pause after 3 denials in a row. |
| 5 | Does `[FR-10]` belong in this sprint or a sprint of its own? | Resolved | No | In this sprint, as Phase 7. The maintainer decided on 2026-12-13 that every listed item is in Sprint 10, split into phases. |
| 6 | Should an edit to a field the binding does not use end the approval, as `[FR-2]` states? | Resolved | No | Resolved on 2026-12-13 as proposed: yes. Any change to a covered entry ends the approval, which is simple to explain and to test. |
| 7 | Are the new crates in `[DES-DEPS]` approved at their exact pins? The maintainer asked for a flexible terminal-interface crate on 2026-12-13. | Resolved | No | Resolved on 2026-12-13. The pins are approved as measured in journal `ARL-D005`, with `signal-hook` pinned at `=0.3.18`. `[DES-DEPS]` is corrected. |
| 8 | The interface principle in the blueprint says "No custom visual design". The overhaul needs it to say that surfaces use the library's standard components, composed with care. Amend it? | Resolved | No | Resolved on 2026-12-13 as proposed: the wording is amended in task 8.1. The copper palette and the contrast tests stay. |
| 9 | Stay on the pinned interface toolkit for this sprint? | Resolved | No | Resolved on 2026-12-13 as proposed: stay. Task 0.3 found that every component Part A needs exists at the pinned version and passed a headless probe. Three need a workaround inside the same library, listed in `[DES-DESKTOP]`. Journal `ARL-D009`. |
| 10 | What does Enter do in the entry list? | Resolved | No | Resolved on 2026-12-13 as proposed: Enter moves to the detail. Copy stays on its own shortcuts. |
| 11 | May the full-screen view stop this client's own timed approval? | Resolved | No | Resolved on 2026-12-13 as proposed: no. The view stays read-only in this sprint. |
| 12 | The exact tier of `[FR-29]` lets an approved requester test guesses against bound values. Accept it with the stated limits? | Resolved | No | Resolved on 2026-12-13. Hits are shown on the desktop only. The CLI is told which files were examined and skipped, and its answer is the same whether or not a value matched. Journal `ARL-D004`. |
| 13 | The context-menu item needs one new extension permission. Accept it? | Resolved | No | Resolved on 2026-12-13: accepted, with a build test that asserts the permission list, the absence of a content script and the content security policy. Journal `ARL-D006`. |
| 14 | One pull request or several? | Resolved | No | Resolved on 2026-12-13 as proposed: three. The debt gate with protocol version 4, then Part A, then Part B. Each gets its own review. |
| 15 | Should a timed approval's row in the overview of `[FR-27]` carry its command? Task 0.5 found that it would let a process holding the bearer list every command that needs no prompt, which the threat model says a client cannot do. | Resolved | No | Resolved on 2026-12-13: no. A row carries the project, the environment, the time left and the uses left. The waiting request keeps its command. Journal `ARL-D004`. |
| 16 | `[FR-3]` needs a logout and user-switch signal. Task 0.2 found that the system notification cannot be registered without `unsafe` code, which the workspace forbids. Which route? | Resolved | No | Resolved on 2026-12-13. The app compares the owner of the console device with its own user on the existing recheck. An attended user switch confirms it in task 1.3. If it fails, user switching becomes a stated limit. There is no exception to the `unsafe` rule. Journal `ARL-D007`. |
| 17 | Git sends a released credential to every other configured helper after a successful operation, and the system Git configures the keychain helper by default. Git never tells a helper the operation. How does `[FR-10]` hold "for that one operation"? | Resolved | No | Resolved on 2026-12-13. Setup writes a helper list for the bound host that starts empty, and `doctor` checks it. The request and the card carry no operation. A binding may name a port, which is compared exactly. Journal `ARL-D007`. |
| 18 | How does a test prove that no control lacks an accessible name? Task 0.3 found that listing a window's accessibility nodes in a test needs the toolkit's base crate as a direct development dependency, which adds four lock-file entries outside the approved list. | Resolved | No | Resolved on 2026-12-14: no new dependency. The icon-button helper takes a required name, so an unnamed control cannot be built, and the attended screen-reader pass covers the rest. See journals `ARL-D009` and `ARL-D032`. |
| 19 | An unsaved draft keeps the vault open and readable without a limit, which `ADR-0001` accepts on purpose. In the Firefox acceptance run a forgotten draft held a vault open for almost seven hours. Should the idle time hide the vault even then? | Resolved | No | Resolved on 2026-12-14: yes. Cover the window and ask for the master password again, and keep the draft in memory (`[FR-33]`). Rejected: locking with an encrypted draft on disk, which adds a new secret file and its recovery cases; and saving or discarding automatically, which can lose or publish an edit. Task 2.11 records it as a new decision record that replaces `ADR-0001`. See journals `ARL-D021` and `ARL-D022`. |

### Dependencies

- Sprint 09 merged to `main` (pull request 6). Done on 2026-12-13.
- The maintainer's attended checks of the Dock badge, notification and screen lock from Sprint 09. Any defect found joins Phase 1.
- Decisions on Open Questions 1 and 7 at gate G0, before task 1.2 and task 4.1 start. Done on 2026-12-13.

<!-- SPRINT-SECTION-END: SPEC -->

---

<!-- SPRINT-SECTION-START: DESIGN (maps to design.md on graduation; promote ### → ##) -->

## 2. Design

> The HOW — architecture, decisions, data model. Mirrors `design/assets/design-template.md`. Use `[DES-X]` anchors on section headings so code `@see` links can be retargeted cleanly after graduation.

### [DES-OVR] Overview

The sprint changes no trust boundary. The desktop stays the only process that opens the vault and decides. No new surface can approve a request, and no new surface receives a value that Sprint 09 did not already release.

Work falls in six groups: tighten when a timed approval ends; rebuild the desktop around the keyboard with components already in the tree; make the extension reachable by shortcut and useful on more login shapes without entering the page; give the CLI a real parser and a separate read-only full-screen view; add read-only commands and shipped text for agents; and reduce what leaks around an approved command.

### [DES-ARCH] Architecture

#### System Context

```text
 person ──▶ desktop: palette, list, notifications, preferences, request cards
 person ──▶ browser: shortcut or context menu ──▶ extension ──▶ native host ──┐
                                                                             ▼
 coding agent ──▶ oxidevault-cli ──▶ local socket ──▶ OxideVault desktop ──▶ KDBX vault
   │   ▲             │  doctor, describe, agent show   (no approval, no value)
   │   │             │  guard, scan local tier         (no desktop contact)
   │   │             │  scan exact tier                (approval; file, line, alias)
   │   │             │  run                            (approval; values to one child)
   │   └─ output ◀── redaction filter  (only when output is captured)
   │
   ├─▶ git ──▶ oxidevault-cli git-credential ──▶ desktop card: host and path ──▶ git
   │
 person ──▶ oxidevault-cli watch ──▶ oxidevault-tui ──▶ local socket  (names and states only)
```

#### Component Diagram

| Component | Change |
| --- | --- |
| `oxidevault-access` | Protocol version 4. New requests and codes in `[DES-API]`. `describe` reads purposes from template comments. Shared matchers for `guard` and `scan`. |
| `oxidevault-app` broker | Grant clock, entry-change and logout endings, per-client limiter, client overview, fill field kinds, exact scan, worktree check, decoy, Git credential request. |
| `oxidevault-app` vault screens | Palette, keyboard list, notifications, resizable panes, standalone generator, preferences, detail actions, accessibility labels. |
| `oxidevault-app` local access screen | Worktree and branch rows, default focus, single-match selection, scan card, Git credential card, paused-client row, decoy flag. |
| `oxidevault-cli` | New parser and completions, width-aware rendering, `doctor`, `describe`, `agent show`, `guard`, `scan`, `git-credential`, `watch` launcher, redaction filter. |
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

`guard` on a finding (standard error, exit 6):

```text
 Inline credential: authorisation header in argument 3.
 Next: bind it to an alias and run the command through `oxidevault-cli run --`.
```

`doctor`:

```text
 OxideVault doctor
   Desktop        reachable
   Protocol       client 4 · desktop 4
   Build          matches the desktop's
   Pairing        paired as “build-agent”
   Vault          unlocked
   Project        /path/to/project · added
   Template       .env.oxidevault · 3 of 3 ready
 All checks passed.
```

On failure the first failed row is followed by one `Next:` line on stderr. A blocked endpoint names the socket path to allow.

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
│ No value is released. The requester learns which files     │
│ and lines contain a bound value.                           │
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

### [DES-GUARD] Guard and scan

One set of matchers serves both commands. It is hand-written and needs no pattern-matching crate.

| Kind | Example shape |
| --- | --- |
| Authorisation header | A header argument that carries a bearer, basic or token scheme with a literal |
| URL password | A URL with a user name and a password before the host |
| Secret assignment | A variable whose name contains password, secret, token or key, assigned a literal and not a reference |
| Password flag | A password or token option with a literal, and tools that take one positionally |
| Known token shape | A literal with a published prefix of a common provider |

- **`guard`** reads the command from standard input, so the text never appears in a second process's arguments. It splits it as a shell would, without running anything. It reports the kind and the argument position. Exit 0 means nothing found and exit 6 means a finding. It contacts nothing and works with the desktop stopped.
- **`scan`, local tier.** The same matchers run over project files, the staged change list from Git, and agent state inside the project: instruction files, tool settings folders and tool server configuration. `--home` adds the same folders under the home folder. Files over 1 MiB and binary files are skipped and listed. It also reports a container build context that does not exclude environment files and agent folders.
- **`scan`, exact tier.** The CLI sends relative paths. The desktop shows a card, and on approval reads each file itself from inside the project folder with no-follow, size-bounded reads, compares the content with the project's bound values and their encoded forms, and shows path, line and alias on the desktop, with a button that copies that report. The CLI is answered with the paths examined and the paths skipped. It is not told whether anything matched, because a requester chooses the files and could otherwise test guesses against bound values. It always asks and has no timed form.

### [DES-WORKTREE] Bindings for a linked worktree

A linked worktree's `.git` is a file that names an administrative folder inside the main repository. That file is under the requester's control, so it is treated as a claim.

1. The desktop reads the claim from the new folder.
2. It resolves the main repository and checks that it is a project this vault already serves.
3. It reads the main repository's own record of that worktree and checks that it points back to the new folder. A claim the bound project does not confirm is ignored without an offer.
4. It checks that the new folder's template has the same digest as the bound project's.
5. It shows the offer: the source project, the aliases and the entries they would use. The person confirms or declines.

A confirmed offer copies bindings. It creates no link between the two folders afterwards: each is its own project, and a later change to one does not reach the other.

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
| Inline-credential check | Ask the desktop to compare with vault values; local patterns | Local patterns for `guard` | A secret typed inline is often one that was never in a vault. A local check needs no approval, gives a requester nothing to probe and works with the desktop stopped. |
| Exact scan | No approval with a rate limit; approval each time | Approval each time, desktop reads the files | An unapproved comparison would let a paired client test guesses. |
| Where redaction runs | Desktop; CLI; not at all | CLI, only when output is captured | The CLI already holds the values to start the child. The desktop never sees child output. |
| Launch when redacting | Always exec; always parent; parent only when captured | Parent only when captured | Terminal runs keep signals and job control exactly as today. |
| Agent pack delivery | CLI writes tool config; files in the repository; text inside the binary | Text inside the binary, printed on request | The pack has the same integrity as the CLI. Writing another tool's configuration is a change the person should make. |
| Git credential scope | Release to environment; credential helper | Credential helper, always asked | Git receives the value on its own channel. The card says the requester receives it, because any process can call a helper. |
| Rate limit location | CLI; desktop | Desktop | A client cannot be trusted to limit itself. |

### [DES-DATA] Data Model

No database. The journal file format gains optional fields only.

```text
binding.use        adds "git_credential"; binding.host: lowercase host, required for that use
binding.decoy      optional flag; a decoy binding holds no entry reference
history.operation  adds "git_credential", "client_paused", "client_resumed",
                   "scan_exact", "worktree_bound", "decoy_tripped"
history.end_reason adds "entry_changed"; "logout" exists and also records a user switch
limiter (memory)   per client: window start, count, consecutive denials, paused_until
declined (memory)  per client and project: until (exists in Sprint 09; now reported)
preferences file   adds pane widths, tags collapsed, appearance; bounded, non-secret
```

A journal without the new fields reads as before. A Sprint 09 build refuses a journal that holds an end reason, a binding kind or a field it does not know, as `[DES-ROLLOUT]` states. The palette, the notification and the full-screen view store nothing.

### [DES-API] API Contracts

```text
protocol version 4 (additive over 3)

authenticate     gains the client's build identifier; the answer carries the desktop's
request  describe         { project, environment }    -> keys[{name, kind, alias?, purpose?, state}]
request  doctor_probe     { project?, environment? }  -> { protocol, build, paired, vault?, project? }
request  client_overview  { }                         -> { vault, paused?, waiting?, approvals[], projects[], recent[], truncated }
request  scan_exact       { project, environment, paths[] }
                                                      -> { examined, skipped[{path, reason}], not_compared: bool } | code
request  worktree_offer   { folder }                  -> { source_project, aliases[] } | none
request  git_credential   { host, path? }             -> { credential { username?, password } } | code
refusal  unsupported_version gains supported, the desktop's version, in answer to a frame of version 4 or later
prepare_fill     gains fields: "both" | "username" | "password"; the login answer carries only those
codes    declined         { retry_after_s }
         client_limited   { retry_after_s }
         cooling_down     { retry_after_s }

cli      oxidevault-cli doctor [--json]
         oxidevault-cli describe [--env <name>] [--json]
         oxidevault-cli agent show <skill|instructions|hooks>
         oxidevault-cli guard [--json]                 (command on standard input)
         oxidevault-cli scan [--staged] [--home] [--exact] [--json]
         oxidevault-cli git-credential <get|store|erase>
         oxidevault-cli run [--no-redact] -- <command>
         oxidevault-cli watch
         oxidevault-cli completions <bash|zsh|fish>
exit     declined = 4, a guard or scan finding = 6, client_limited and cooling_down = 7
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

`describe`, `doctor_probe` and `client_overview` release no value and need no approval. `scan_exact`, `worktree_offer` and `git_credential` always ask. The existing provider code `rate_limited` keeps its meaning, which is why the client limit has its own name. Bounds: 512 paths and 16 MiB a scan, 64 projects, 8 approvals and 50 activity rows an overview.

### [DES-FILES] File Structure

| File | Purpose |
| --- | --- |
| `crates/oxidevault-access/src/protocol.rs` | Version 4, new requests and codes. |
| `crates/oxidevault-access/src/template.rs` | Purpose comments for `describe`. |
| `crates/oxidevault-access/src/view.rs`, `sanitize.rs`, `matchers.rs` | New. Shared view model, string sanitising, credential matchers. |
| `crates/oxidevault-app/src/access/grants.rs` | Clock source, entry-change and logout endings. |
| `crates/oxidevault-app/src/access/limiter.rs`, `overview.rs`, `scan.rs`, `worktree.rs` | New. Limiter, client overview, exact scan, worktree check. |
| `crates/oxidevault-app/src/access/mod.rs`, `store.rs` | Wire the above, declined code, Git credential, decoy. |
| `crates/oxidevault-app/src/access/ui/waiting.rs`, `clients.rs`, `bind.rs` | Card rows and focus, scan and Git cards, paused row, new binding uses. |
| `crates/oxidevault-app/src/palette.rs`, `notify_ui.rs`, `preferences_ui.rs` | New. Palette, notifications, preferences screen. |
| `crates/oxidevault-app/src/actions.rs`, `shell.rs`, `entry_list.rs`, `entry_detail.rs`, `generator.rs`, `prefs.rs`, `session.rs` | Action table, panes, list keys, detail actions, standalone generator, stored layout, copy feedback. |
| `crates/oxidevault-cli/src/args.rs`, `doctor.rs`, `describe.rs`, `agent.rs`, `guard.rs`, `scan.rs`, `git.rs`, `redact.rs`, `watch.rs` | New. Parser and the new commands. |
| `crates/oxidevault-cli/src/run.rs`, `main.rs`, `render.rs`, `guide.rs` | Launch mode choice, routing, width-aware rendering, messages. |
| `crates/oxidevault-cli/assets/agents/` | Skill, instructions snippet and hook examples, included in the binary. |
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

- `data-encoding` and `sha2`, already workspace dependencies, are used by the CLI for encoded forms and the build identifier.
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
- **Full-screen view.** It holds no value and can decide nothing. The overview is scoped to the asking pair. A timed approval's row carries no command. A poll never counts as user activity, so an open view cannot keep a vault unlocked. While the vault is locked the answer carries no row. A decoy binding reads as a normal bound alias. Strings from the desktop are sanitised before drawing. It never starts unless a person is at a terminal.
- **Parser change.** Arguments after `--` reach the child untouched. A test holds the pass-through byte for byte.
- **Guard.** Patterns only. It reads its input from standard input and never repeats the match. A secret with no recognisable shape passes, and the documents say so.
- **Exact scan.** A requester chooses the files, so an answer that named matches would let it test about 800,000 guesses in one approved scan. A length floor does not stop that for a long value with a short unknown part. So matches are shown on the desktop only, and the CLI answer is the same with and without a match. `not_compared` is a yes or no. The comparison reads every file to the end. The other limits stay: it always asks, values under 20 bytes are not compared, and each scan is recorded.
- **Exact scan as a file reader.** No file content leaves the desktop. Each path is relative, has no parent part and resolves inside the project folder. Every part of the path is opened without following links. Only regular files are read, and the kind is checked on the open handle. The total is counted on bytes read.
- **Worktree offer.** A claim counts only when the bound project's own records confirm it and the template is the same. Nothing is applied without a confirmation.
- **Decoy.** A decoy holds no value and no entry reference. A trip pauses the client before any other request is answered.
- **Redaction limits.** It masks exact matches of each bound value and its whole-value base64, hexadecimal, percent-encoded and JSON-escaped forms, including across write boundaries, using a rolling buffer no longer than the longest form. A partial, transformed or re-encoded value is not masked. A child that writes to a file or a socket is not covered.
- **Redaction memory.** The CLI holds the values for the life of the child when redacting. They are zeroised on exit. Nothing is written to disk.
- **Git credential.** The helper answers only for a host with a binding. The host and path come from the requester and are labelled so. Git sends the path only when `credential.useHttpPath` is set, and never sends the operation. After a success Git offers the credential to every configured helper, so setup writes a helper list for the bound host that starts empty and then names ours, and `doctor` reports a host whose list does not. A binding may name a port, which is compared exactly. HTTPS only. The helper refuses a host that differs from the binding's host by case-insensitive exact match. It has no timed form and counts toward the limiter.
- **Limiter.** Counted on the desktop per paired client. A paused client's requests create no card and no notification. `client_overview` has its own cap and does not consume the request allowance.
- **Agent pack.** Text only, inside the binary. It instructs an agent to use `run`, `describe` and `guard` and never to ask for a value. It contains no entry names.
- **Build identifier.** It detects a stale or shadowed helper. It is not tamper protection, because a replaced CLI can report any identifier.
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
| `doctor` cannot reach the endpoint | Distinguish missing socket, permission denied and connection refused. One next step each. |
| Git asks for an unbound host | Print nothing, exit 0, so Git tries its next helper. |
| Redaction filter fails to write | Stop the child's stream, report on stderr, exit non-zero. Never fall back to unfiltered output. |
| Version mismatch | Refuse with both versions named. |
| `watch` without a terminal, or the full-screen program missing | Exit 2 with one `Next:` line. Draw nothing. |
| Full-screen view loses the desktop | Show the state and the next step. Keep polling with a back-off. |
| Full-screen view panics or is terminated | Restore the terminal first, then exit non-zero. |
| `guard` receives input it cannot split | Report `unparsed`, exit 6, so a hook fails closed. |
| `scan` meets an unreadable or oversized file | Skip it and list it. The exit code reflects findings only. |
| Worktree claim not confirmed | No offer. `setup` continues as for a new project. |
| A stored pane width is out of range | Use the default. |
| A component is missing at the pinned version | Use the nearest existing one and record the substitution. |

### [DES-TEST] Testing Strategy

- **Unit.** Clock source with an injected clock, limiter windows, redaction across split writes and encodings, template purpose parsing, matcher corpus, shell splitting, Git helper input parsing, palette index contents, preference bounds.
- **Broker.** Entry move, recycle, delete and edit; logout handler; the six negative tests; declined, limit and cool-down codes; overview scoping between two pairs; exact scan path confinement; worktree claims, including a forged one; decoy trip.
- **Desktop.** Interface tests through the real controls for the palette, list keys, notification, pane resize and the new cards. A test that enumerates icon-only controls.
- **CLI.** Existing golden files unchanged for results and JSON. New golden files for parser errors and new commands. `doctor` states against a scripted broker. No-value leak scan. Redaction with a pipe and with a pseudo-terminal.
- **Full-screen view.** Update function with scripted messages. Snapshots from an in-memory backend at 80 by 24. One pseudo-terminal test for entry, exit and restore after a signal. A subprocess test for refusal when piped.
- **Extension.** Unit tests for the three login shapes and the refusals. Smoke tests on Chromium and Firefox for the shortcut and the context menu. The leak matrix on both builds.
- **Git.** A local bare repository over a test HTTPS server on a loopback address, with a synthetic credential.
- **End to end.** `attended.sh` subcommands against the bundle. The Intel lint. Platform CI for the desktop.
- **Agent-led acceptance.** After the automated checks pass and before the attended run, an agent that did not write the code works through `fixtures/local-access/acceptance.md` against the built bundle. It follows the walkthrough as written, so a step it cannot follow is a documentation defect.
  - **Roles.** The agent plays the requester in a terminal and a browser, and the person at the desktop. It answers cards through the real window with pointer and keys.
  - **No back door.** The product gains no flag, request or build setting that approves on a person's behalf. A terminal still cannot approve its own request.
  - **Isolation.** A copy of the synthetic vault, a throwaway home and local access folder, fresh browser profiles and a scratch project. No real vault, profile, account or credential is opened.
  - **Evidence.** For each scenario the journal records the step, the expected and the observed outcome, and pass, fail or blocked, with the platform, revision and build command.
  - **Screen catalog.** The run captures every screen and state it reaches: desktop windows, dialogs and cards, the extension popup and its pages, and CLI output as text. Each capture is named by surface, screen and state and taken at full size. The scratch project sits on a neutral path so that no capture shows a user name or a local path. The catalog stays outside the repository; the maintainer chooses any image that is published.
  - **Interface and experience.** Acceptance covers how each surface looks and is used, not only what it permits. From the catalog and the run, the agent reviews each surface for layout and hierarchy, wording, empty, waiting and error states, feedback after each action, keyboard reach, and consistency between surfaces, and it notes each step where it hesitated or mis-clicked. A defect that stops a person from finishing a scenario fails acceptance. The rest are fixed or filed.
  - **Limits.** It does not replace the independent review or the attended run. What an agent cannot do, such as a physical key press in a browser or a screen-reader pass, is listed for the maintainer.
- **Attended.** The maintainer's run of Part A on screen, and one pass with the system screen reader.
- **Review.** An independent review of the grant, limiter, overview, scan, worktree, redaction and Git changes before the sprint closes.

### [DES-ROLLOUT] Migration / Rollout Plan

- No data migration. Protocol 4 requires the CLI, the full-screen program, the native host and the desktop from the same build.
- Three pull requests in order: the debt gate with protocol version 4, Part A, Part B. Each passes `scripts/check.rs` on its own.
- Desktop changes outside local access reach every platform in the next release. Local access, the CLI and the full-screen view stay a preview on Apple silicon development builds.
- Rollback: revert the part's branch. The local access journal is forward-only. The Sprint 09 build reads it strictly, so once this build has written a record that build does not know, it refuses the whole journal, reports that it could not read local access history, and local access cannot be turned on. The debt gate writes such a record when an approval ends with `entry_changed`; Part B adds the `git_credential` and decoy bindings. Nothing is released in that state. Recovery is to remove the local access journal and pair again: pairings, bindings and projects are lost, and vault files are not touched. Preferences keys the older build does not know are ignored.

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
| G2 | Phases 2 to 4 | Part A passes the attended run. Several pull requests: #11 and a second one for the desktop, then the extension and the CLI |
| G3 | Phases 5 and 6 | Whether anything found changes Phase 7 |
| G4 | Phase 8 | The sprint closes with its last pull request |

After G1, Phases 2, 3 and 4 touch separate files and run as three lanes. Within Part B, groups 5.1 to 5.5 and 6.1 to 6.5 run in parallel once task 4.1 has landed, because they add commands to the new parser. Phase 8 runs last.

### Working location and execution rules

- **Checkout.** Each pull request of the sprint has its own linked checkout, so that a fix to an open one stays apart from later work. The first is on branch `feat/sprint-10-agent-ready-local-access`, cut from `main` at `26c95b2`. The second, `feat/sprint-10-desktop`, was stacked on it and now targets `main`. The third, `feat/sprint-10-desktop-polish`, is stacked on the second and holds the open criteria of groups 2.3, 2.6, 2.8 and 2.10. A checkout is used again once its pull request is merged. Implementers that work at the same time get a temporary checkout each, which is removed when its work is integrated.
- **Sprint folder.** The sprint record is `docs/specs/900-sprint/10-agent-ready-local-access/` in that checkout: this brief and `journal.md`. Probe results, commands, evidence and limits go in that journal.
- **Phase 0.** Probe code lives outside the checkout and is never committed. Phase 0 changes no tracked file except the journal and the checkboxes of this brief.
- **One task group, one implementer.** A coordinator assigns each task group and integrates the result. An implementer can be a subagent. The `files` comment lists what a task may create or edit, and two tasks in the same wave never share a file.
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

#### 5.1 doctor

<!-- files: crates/oxidevault-cli/src/doctor.rs, crates/oxidevault-cli/src/args.rs, crates/oxidevault-app/src/access/mod.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-5] [NFR-1] [DES-UI] [DES-ARCH] -->

- [ ] `doctor` reports the nine states in the acceptance criterion against a scripted broker.
- [ ] A blocked endpoint names the socket path to allow, and a differing build is reported as stale.
- [ ] `--json` is one document and no value is printed.

#### 5.2 describe

<!-- files: crates/oxidevault-cli/src/describe.rs, crates/oxidevault-access/src/template.rs, crates/oxidevault-cli/src/args.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-6] [NFR-1] [DES-API] -->

- [ ] A comment on the line above a key becomes its purpose.
- [ ] `describe` and `describe --json` list kind, alias, purpose and readiness for the fixture project.
- [ ] No value and no entry title is printed, including literal values.

#### 5.3 Agent pack

<!-- files: crates/oxidevault-cli/assets/agents/, crates/oxidevault-cli/src/agent.rs, crates/oxidevault-cli/src/args.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-7] [NFR-7] [DES-FILES] [DES-SEC] -->

- [ ] The skill, instructions snippet and hook examples are held in the binary and name no entry and no value.
- [ ] The hook examples route a credential command to `run` and call `guard`.
- [ ] A test confirms the CLI writes no file outside the project.

#### 5.4 guard

<!-- files: crates/oxidevault-access/src/matchers.rs, crates/oxidevault-cli/src/guard.rs, crates/oxidevault-cli/src/args.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-28] [NFR-1] [DES-GUARD] [DES-ERR] -->

- [ ] Each pattern kind is flagged in a corpus, and the same commands rewritten to use `run` pass.
- [ ] Output names the kind and position and never repeats the match.
- [ ] Input that cannot be split exits 6, and the command works with the desktop stopped.

#### 5.5 Bindings for a linked worktree

<!-- files: crates/oxidevault-app/src/access/worktree.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/ui/bind.rs, crates/oxidevault-cli/src/main.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-30] [DES-WORKTREE] [DES-SEC] [DES-DATA] -->

- [ ] A confirmed claim with the same template shows the offer, and bindings apply only after confirmation.
- [ ] A forged claim, a claim for an unknown project and a changed template each get no offer.
- [ ] The result is recorded in history.

### Phase 6: Part B, leak reduction

> Ref: [DES-SEC], [DES-GUARD], [FR-8], [FR-9], [FR-29], [FR-31]

#### 6.1 Redaction of captured output

<!-- files: crates/oxidevault-cli/src/redact.rs, crates/oxidevault-cli/src/run.rs, crates/oxidevault-app/src/access/ui/waiting.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-8] [NFR-1] [DES-SEC] [DES-DEC] -->

- [ ] With a pipe, a bound value and each encoded form is replaced with the marker, including across split writes.
- [ ] With a terminal, the CLI replaces itself as before and output is unchanged.
- [ ] `--no-redact` is carried in the plan and shown on the request card.
- [ ] Exit status and signals of the child are passed through in the piped mode.

#### 6.2 Rate limit and cool-down

<!-- files: crates/oxidevault-app/src/access/limiter.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/ui/clients.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-9] [DES-ERR] [DES-UI] -->

- [ ] A client over the rate receives `client_limited` and no card is created.
- [ ] Three denials in a row pause the client, and **Resume** on the Clients tab lifts the pause.
- [ ] Pause and resume are recorded in history.

#### 6.3 scan, local tier

<!-- files: crates/oxidevault-cli/src/scan.rs, crates/oxidevault-access/src/matchers.rs, crates/oxidevault-cli/src/args.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-29] [NFR-1] [DES-GUARD] -->

- [ ] A planted synthetic token is found in a project file, a staged change and an agent state folder.
- [ ] The report gives file, line and kind without the token, and lists skipped files.
- [ ] No file is modified, and `--home` is off unless asked.

#### 6.4 scan, exact tier

<!-- files: crates/oxidevault-app/src/access/scan.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/ui/waiting.rs, crates/oxidevault-cli/src/scan.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-29] [DES-GUARD] [DES-SEC] [DES-API] [DES-UI] -->

- [ ] The card states the project, file count, size and how many values are compared.
- [ ] After approval the desktop shows path, line and alias for a planted bound value. The CLI answer is byte-identical with and without a match. Denied, nothing is shown.
- [ ] Every part of a path is opened without following links, only regular files are read, and the total is counted on bytes read, with a test for each.
- [ ] A path outside the project, a symlink and a value under 20 bytes are each refused or skipped, with a test.

#### 6.5 Decoy binding

<!-- files: crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/ui/bind.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-31] [DES-DATA] [DES-SEC] -->

- [ ] A decoy binding stores no entry reference and never releases a value.
- [ ] A request that names it pauses the client, shows the alert and is recorded.

### Phase 7: Part B, Git credential helper

> Gate G3 precedes this phase. Ref: [DES-API], [FR-10]

#### 7.1 Broker and binding

<!-- files: crates/oxidevault-app/src/access/mod.rs, crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/src/access/ui/bind.rs, crates/oxidevault-app/src/access/ui/waiting.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-10] [DES-DATA] [DES-UI] [DES-SEC] -->

- [ ] A binding of use **Git credential** stores a host and is refused without one.
- [ ] A request for a bound host shows the card with the host, and the path when Git supplies it, labelled as supplied by the requester. The card shows no operation.
- [ ] A binding may name a port. A request matches only when host and port are equal.
- [ ] A request for an unbound or mismatched host is refused without a card.

#### 7.2 CLI helper

<!-- files: crates/oxidevault-cli/src/git.rs, crates/oxidevault-cli/src/args.rs -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-10] [NFR-1] [DES-API] [DES-ERR] -->

- [ ] `git-credential get` parses Git's input and prints the credential on approval.
- [ ] An unbound host and a denial print nothing and let Git fall through.
- [ ] `store` and `erase` do nothing and exit 0.
- [ ] `setup` for a Git credential binding shows, and on confirmation writes to the repository's own Git configuration, a helper list for that host that starts empty and then names this helper.
- [ ] A test with a recording helper configured ahead of ours shows that it receives nothing for the bound host after a successful operation.
- [ ] `doctor` reports a bound host whose helper list does not start empty.
- [ ] A test pushes to a local repository over a loopback HTTPS server with a synthetic credential.

### Phase 8: Documentation, verification, acceptance and attended qualification

> Ref: [DES-TEST], [DES-ROLLOUT], [NFR-1] to [NFR-8]

#### 8.1 Documentation

<!-- files: fixtures/local-access/README.md, docs/security/threat-model.md, README.md, docs/specs/00-blueprint/blueprint.md, extensions/browser/README.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-5] [FR-6] [FR-7] [FR-8] [FR-28] [FR-29] [DES-SEC] [DES-ROLLOUT] -->

- [ ] The walkthrough covers the palette, the shortcut fill, `watch`, `doctor`, `describe`, the agent pack, `guard`, `scan`, piped redaction and the Git helper.
- [ ] The threat model states the limits of redaction, `guard`, the exact scan, the worktree offer, the build identifier and the Git card's requester-supplied fields.
- [ ] The README status table and the blueprint reflect what is built, and the interface principle carries the wording agreed under Open Question 8.

#### 8.2 Verification and review

<!-- files: docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-1] [NFR-2] [NFR-3] [NFR-4] [NFR-5] [NFR-6] [NFR-7] [DES-TEST] -->

- [ ] `scripts/check.rs`, the desktop-and-browser tests, both smoke tests and the Intel lint pass on the final tree.
- [ ] The leak scan finds no bound value in output, snapshots, logs, journal or history.
- [ ] An independent review of the grant, limiter, overview, scan, worktree, redaction and Git changes is recorded, with findings at medium and above fixed.
- [ ] The lock file shows only the approved crates, by name and count, and the packaging lists the full-screen program.

#### 8.3 Agent-led acceptance run

<!-- files: fixtures/local-access/acceptance.md, fixtures/local-access/README.md, docs/specs/900-sprint/10-agent-ready-local-access/journal.md -->
<!-- @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [NFR-8] [NFR-1] [NFR-6] [FR-11] [DES-TEST] [DES-SEC] -->

- [ ] `acceptance.md` lists the scenarios, each with its steps, its expected outcome and the acceptance criterion it proves. It covers every Must Have requirement that a person can observe.
- [ ] Desktop: unlock, the palette, list keys, copy with its countdown, pane sizes across a restart, the generator, preferences and theme, and on the local access screen pairing, binding, a single approval, a timed approval, stop, pause, and a timed approval ended by moving its entry.
- [ ] Extension, on Chromium and on Firefox: a fill from the popup, the shortcut and the context menu; the three login shapes; a refusal on a page without HTTPS and on a changed document; a denial; and the first-run page.
- [ ] CLI: completions, pairing, `setup`, `status`, `run` once and under a timed approval, `doctor` with the desktop stopped, the vault locked and a key unbound, `describe`, the agent pack, `guard`, both tiers of `scan`, piped redaction, `watch` in a pseudo-terminal, the declined wait, the client limit, the worktree offer, a decoy trip, the Git helper and a usage error.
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
| 6.x | [FR-8], [FR-9], [FR-29], [FR-31], [NFR-1] | [DES-SEC], [DES-DEC], [DES-ERR], [DES-UI], [DES-GUARD], [DES-API], [DES-DATA] |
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
