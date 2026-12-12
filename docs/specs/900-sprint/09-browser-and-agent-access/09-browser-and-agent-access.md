---
afx: true
type: SPRINT
status: Approved
owner: "@rixrix"
version: "1.9"
created_at: "2026-12-09T11:02:04.000Z"
updated_at: "2026-12-11T13:30:00.000Z"
tags: ["09-browser-and-agent-access", "sprint"]
approval:
  spec: Approved
  design: Approved
  tasks: Approved
---

# Local CLI, agent requests and browser fill — Sprint 09

<!-- SPRINT-SECTION-START: SPEC -->

## References

- **Baseline**: [Sprint 08 desktop security timers](https://github.com/rixrix/oxidevault/blob/7b7699d35f486f688a09ed600b539a4cc7a78508/docs/specs/900-sprint/08-security-timers/08-security-timers.md) at `7b7699d`
- **Journal**: [Sprint journal](journal.md)

## 1. Spec

### Problem Statement

A developer needs to run a project with vault-backed configuration, ask a local coding tool about a build, and sign in to a website. Today each workflow requires the developer to handle a credential separately. The desktop should show who will receive which data before it releases a credential or acts on a request.

### Delivery order

Desktop vault management and session safeguards provide the foundation. Sprint 09 starts the additional-clients phase. Deliver the terminal workflow first, then a read-only GitHub operation, then Chromium fill. All three use the same unlocked desktop session. The CLI must also validate a project template offline in CI.

Revision 1.5 follows the first hands-on run of the build. The run showed that the approval path works and that the setup path does not: the binding form was hard to find, one value took one pass through the screen, removals happened without confirmation or record, and the terminal gave no guidance. Phase 6 makes setup start from the project, adds guided CLI commands and environments, and moves the extension to TypeScript on WXT with Chromium and Firefox targets. Revision 1.6 adds three acceptance gates to Phase 6: a minimal child environment, one pending approval per pair and browser leak tests. Earlier observations remain evidence for the build on which they were recorded.

Revision 1.7 follows the maintainer's second hands-on run, through the Chrome fill. The mechanics held. The presentation did not: flat screens, a setup guide with wrong states, terminal output without structure, and a click for every run. Phase 7 restructures all three surfaces around standard components and a visible next step, adds listing commands, lets one vault serve several projects at once, and adds approval of one exact plan for a limited time.

### User Stories

#### Primary Users

A developer who keeps project credentials in a KDBX vault and works on one machine with the desktop open, a terminal, a local coding tool and a Chromium browser.

#### Stories

**As a** developer **I want** to start a project command with vault-backed environment values after one approval **so that** no credential is written to a project file or pasted into a terminal.

**As a** developer using a coding tool **I want** the tool to learn whether a build passed **so that** it never holds the GitHub token.

**As a** developer new to a project **I want** one guided command and one screen that lists what the project needs **so that** I can reach a first approved run without reading a guide.

**As a** developer with dev, staging and production settings **I want** each environment bound separately **so that** approving a dev run never releases a production value.

**As a** developer **I want** to fill a login form from the desktop vault **so that** the selected login reaches only the page I approved.

### Terms

| Term | Meaning in this sprint |
| --- | --- |
| Desktop session | One unlocked vault in the running desktop. It ends at lock, vault switch or quit. |
| Pair | A one-time enrollment of one client installation in one role, `terminal` or `browser`. A pair belongs to the desktop installation and OS user. It identifies an enrollment and a user-given label. It does not prove which program is calling. |
| Local access | A per-vault switch, off by default. Requests for a vault are refused while its switch is off. |
| Project | The canonical directory that contains `.env.oxidevault`. |
| Alias | A case-sensitive name matching `[A-Za-z_][A-Za-z0-9_]*`. |
| Purpose | `run` (the value enters a child's environment) or `workflow_status` (the desktop uses the value for one provider lookup). |
| Binding | A desktop record that maps vault, project, alias and purpose to one entry and one eligible field. |
| Eligible field | UserName, Password, URL or a custom string field of an entry that is neither in the recycle bin nor expired. TOTP, attachments and history versions are excluded. |
| Operation | One `run`, one `workflow_status` lookup or one browser fill. |
| Approval | The user's **Allow once** on a desktop prompt. It permits one operation and expires 60 seconds after the prompt opens. |
| Caller | The pair ID, role and label recorded for a request. |
| Client | One paired terminal session or browser, shown with its label. A coding session can pair as its own client. |
| Grant | A person's approval of one exact `run` plan for a limited time and number of uses, held in the desktop's memory. |

### Requirements

#### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| [FR-1] | Ship a separate Rust executable named `oxidevault-cli`. Keep `oxidevault` as the desktop entry point with unchanged arguments. The CLI reads no tool-specific configuration, so a local shell, editor terminal or coding tool uses the same commands and receives the same results. | Must Have |
| [FR-2] | `oxidevault-cli check` parses `.env.oxidevault` in the working directory. It reports each malformed declaration by line number and key without printing the value, and lists required aliases by name. When the CLI is paired, the desktop is running, the vault is unlocked and local access is enabled and not suspended, it reports each alias as `ready` or `missing`. Otherwise it reports `bindings: unchecked`. Use `offline` for an explicit offline check, `desktop unavailable` for an unreachable endpoint and `unpaired` for missing enrollment or rejected authentication. A connected authenticated peer can report `locked`, `disabled`, `busy` or `suspended`. Never infer vault state from a missing socket. `--offline` performs no IPC. A readiness answer never reads the field value. | Must Have |
| [FR-3] | In the desktop, create a binding for a project alias and purpose by choosing one entry and one eligible field. List, edit and revoke bindings locally. Authority comes only from desktop bindings. A project file declares names. It cannot create, widen or redirect a binding. | Must Have |
| [FR-4] | `oxidevault-cli run -- <command> [args...]` requests one release of template values to its paired terminal. The official CLI attempts the displayed command at most once, with only the platform baseline from [DES-RUN] and the approved template assignments. Approval authorizes disclosure to that pair; it cannot establish what a modified client executed. The prompt identifies the recipient as the paired terminal and shows the canonical project path, the resolved absolute executable path, the arguments, every template-supplied key and, for each bound key, the alias, entry title and field name. It never shows a field value. Denial, a missing binding, expiry, a plan that changed after the prompt or an unavailable desktop starts no child and returns a non-zero status. | Must Have |
| [FR-5] | `oxidevault-cli agent workflow-status --binding <alias> --ref <40-hex-sha>` requests the status of the one GitHub Actions workflow configured on that binding for that commit. The desktop prompt shows the repository, workflow and revision. After approval the caller receives only `status`, `conclusion` and an optional `failed_job` name. Distinguish an empty successful list, an ambiguous 404, explicit authentication or permission refusal, rate limiting and provider unavailability. A failing build is a successful lookup. | Must Have |
| [FR-6] | Pair a Chromium extension through explicit desktop consent. When the user clicks the extension action on a tab whose top-level document is HTTPS, the desktop offers the entries whose URL has the same scheme, host and effective port. V1 performs no subdomain or registrable-domain matching. The user selects an entry and approves in the desktop. The native host and paired extension transport the selected fields. The official extension writes them once into the approved document. Page scripts can read the values and respond to input events. OxideVault never initiates form submission. The desktop can revoke the pair. Qualify Google Chrome stable; run automation in Chromium. | Should Have |
| [FR-7] | Record each request in desktop-local access history with operation type, caller, scope, UTC time and outcome. Use opaque entry and local project/binding or origin identifiers for history. Resolve display labels on demand while the matching vault is open. Never persist entry titles. It excludes field values, arguments and child output. Outcome is one of `approved`, `delivered`, `failed`, `denied`, `expired`, `cancelled` or `unknown`. Keep the latest 500 completed records. | Must Have |
| [FR-8] | Binding starts from a project. Given a project folder, chosen in the desktop or named by a paired terminal through `setup`, the desktop parses the template and lists every alias with its environment key and state: bound, unbound, or bound to an entry or field that no longer qualifies. The user binds an alias by choosing an entry and one eligible field from a search inside that screen. No alias is typed, and no entry needs to be selected beforehand. A folder named by a terminal is shown for confirmation before its template is read. | Must Have |
| [FR-9] | The CLI guides its user. `oxidevault-cli setup` checks the template, pairs the terminal if needed, asks the desktop to show the project's bindings, reports each alias as it becomes ready and prints the `run` command to try. `oxidevault-cli status` reports whether the desktop is reachable, local access is enabled, the vault is unlocked, the terminal is paired and each alias is ready, as text or with `--json`. Every command has `--help` with one example. A command that waits for the desktop prints one line on stderr naming the desktop and the time limit. Every failure names the next step. No message contains a field value. Exit statuses from [FR-2], [FR-4] and [FR-5] are unchanged. | Must Have |
| [FR-10] | `--env <name>` on `check`, `status`, `setup` and `run` selects `.env.oxidevault.<name>` in the working directory. Without the flag the commands read `.env.oxidevault`. A name is 1 to 32 characters of lowercase ASCII letters, digits, `-` and `_`, starting with a letter or digit. The environment is part of a binding's scope, so one alias can map to different entries per environment. The approval prompt and history show the environment. An approval for one environment never applies to another. | Must Have |
| [FR-11] | The local access screen is grouped into status, pending requests, projects, clients, browser setup and activity. A selected option is distinguishable without relying on shade. Every save, revoke and failure shows a notice that says what changed. Revoking a pair or binding asks for confirmation and names the target. Copy actions exist for commands and template lines and never for a field value, a pairing code or a pair token. A pending request raises a system notification and never takes focus. History also records enable, disable, pair, revoke, bind and unbind. | Must Have |
| [FR-12] | The browser extension is written in TypeScript and built with WXT, with no interface framework, from one source tree. It produces a Chromium Manifest V3 build and a Firefox Manifest V3 build with an event-page background for Firefox 153 or later. Pairing and fill behave as [FR-6] states in both, except for the storage difference recorded in [DES-EXT]. The desktop registers and removes the native host for each browser listed in [DES-EXT]; each reads its own registration folder. A Safari build waits on Open Question 8. | Must Have |
| [FR-13] | Every surface leads to the next step. Each state of the desktop screen, each CLI result that is not ready and each extension popup state names one next action. Setup has a terminal track and a browser track, and a step is marked done only from recorded state. Hints appear where they are needed: under a heading, beside a disabled control and in an empty area. A person can connect a project and a browser from a clean profile without opening the walkthrough. | Must Have |
| [FR-14] | The desktop screen follows [DES-SCREENS]. It uses the interface library's components as mapped in [DES-UX], in place of hand-built rows of text: a status header with counts, waiting requests and active grants above the tabs, a table for each list, description lists for request cards, and a stepper for first-run setup. Program path, arguments and project path on a request card are shown whole. A selected item carries a mark as well as a highlight. | Must Have |
| [FR-15] | CLI output follows [DES-OUTPUT]: labelled, aligned sections with spacing. Results go to standard output; the waiting line, errors, next steps and hints go to standard error. With `--json`, standard output is exactly one JSON document in every state, indented on a terminal and one line when piped. `status --all` reports every environment the folder declares, and `projects` lists the projects bound in the open vault. No output contains a field value. | Must Have |
| [FR-16] | The extension popup follows [DES-POPUP]. It carries the OxideVault logo and is built from a small set of standard components that share the desktop's design basis, with no interface framework. It shows one named state at a time with a heading, an explanation, one primary action and a hint. Every failure of the fill path has a named state with a next step. | Must Have |
| [FR-17] | One unlocked vault serves several project folders at once. Projects can be added from the desktop as well as from a terminal. Each terminal session can pair as its own labelled client, so sessions do not wait on each other. Requests name their project first. A project can be paused on its own, and activity filters by project and client. A binding never applies outside its folder and environment. | Must Have |
| [FR-18] | A `run` request can be approved for a limited time. The grant covers only the exact approved plan: client, project, environment, template digest, program identity, arguments and bindings. The person picks its lifetime from five options: 15 minutes, 30 minutes, 1 hour, 4 hours, or a custom time from 5 minutes to 12 hours. It is limited in uses, is held in memory only, is listed with a stop action, and ends at lock, idle suspension, pause, turn-off, vault switch, quit, revocation, project removal and any change to a covered binding or template. At approval the person may choose to let the grant keep working after the vault locks. Such a grant holds only the values of its own bindings, apart from the vault, and the vault still locks on its normal timer. It ends at its time limit, its use limit, a stop action, quit, logout and any change to what it covers. Every use is recorded. Pairing, adding a project, a browser fill and a workflow-status lookup always ask. | Must Have |

#### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| [NFR-1] | Authorisation | Only a paired client of the same OS user can request vault operations. Enrollment is limited to the explicit desktop pairing window. A terminal pair cannot request a fill and a browser pair cannot request a run or lookup. Each authenticated pair can hold one pending approval across all its connections. A concurrent request needing approval returns `busy` before any new card or notification. One approval permits one broker dispatch against one desktop session and one recipient. A purpose-limited provider operation fixes the API destination; an environment handoff authorizes the paired terminal to receive reusable values. Lock, vault switch, pair revocation, binding edit, disabling local access, idle suspension or the 60-second deadline invalidates every outstanding approval. Client traffic never counts as user activity for the idle timer. Software controlling the same OS account or an enrolled client is outside this protection. |
| [NFR-2] | Confidentiality and integrity | OxideVault never writes decrypted field values to project files, temporary files, history, diagnostics or test evidence. Approved recipients can retain values after delivery. Browser qualification uses unique synthetic field markers to check observable outputs after approval, denial and navigation. Automated tests use synthetic data. Every operation in this sprint is read-only for the vault: KDBX bytes and unsaved editor state are unchanged afterwards. |
| [NFR-3] | Layering | KDBX access stays behind the desktop's existing vault service. CLI parsing, browser protocols, operating-system transport, provider access and approval policy live outside the UI-independent vault core. The CLI and native host link neither the vault core nor GPUI. |
| [NFR-4] | Platform gating | Local access is offered on an OS only after that platform's transport proof and qualification pass. On any other platform the desktop reports the feature as unavailable and opens no endpoint. Results are recorded per OS and architecture. |
| [NFR-5] | Extension supply chain | Dependencies are pinned to exact versions with a committed lockfile and installed with lifecycle scripts disabled, with the build tool's preparation step run explicitly. The extension loads no remote code and declares a content security policy that forbids it. The same commit produces byte-identical builds on two runs and on a second machine with a different OS and architecture, which is what a store review rebuild compares. Built output is not committed. |
| [NFR-6] | Interface consistency | The desktop, the CLI and the extension use the same terms for the same things. No state is conveyed by colour alone. Every control in the desktop screen and the popup is reachable by keyboard and has a name. No surface adds a custom visual design or an interface dependency. |

### Acceptance Criteria

- [ ] [FR-1] [FR-2] [FR-3] From an editor terminal, check a sample template with `--offline`, observe a missing binding with the desktop connected, bind it, and repeat to observe `ready`. A typo identifies the offending line and key without showing the value.
- [ ] [FR-4] Launch synthetic Rust and Python child programs through the real CLI and desktop. Each verifies its expected environment value internally and reports only success. Assert that unrelated caller credentials and runtime startup settings are absent in the child and the parent is unchanged. Deny a second launch and verify the child never started.
- [ ] [FR-5] Exercise the GitHub lookup through actual local IPC against a controlled provider fixture. Denial results in zero provider requests. With a person present, compare an approved live lookup against the same run in GitHub, and record both results.
- [ ] [FR-6] Drive a clean Chromium profile, registered native host, real desktop session, synthetic KDBX and local HTTPS form. Assert that the chosen fields fill once, the form remains unsubmitted and navigation during approval cancels the fill.
- [ ] [FR-7] [NFR-1] [NFR-2] Cover lock during dispatch, vault switch, revocation, idle with unsaved edits, duplicate requests, concurrent clients and stale approvals. Race two connections from one pair and admit exactly one approval while a different pair can queue. Check vault bytes, editor content, client output and history for the expected outcomes.
- [ ] [FR-8] [FR-9] On a clean profile, run `setup` in a project with three aliases across two entries. Reach `ready` for all three without typing an alias in the desktop and without leaving the local access screen, then complete an approved `run`.
- [ ] [FR-9] For each terminal state a person can cause, the CLI message names the next step. `status --json` parses and contains no field value.
- [ ] [FR-10] Bind one alias to different entries for two environments. Approve a run for the first and verify the second still asks, and that each child receives its own environment's value.
- [ ] [FR-11] Revoke asks before acting. Each of enable, disable, pair, revoke, bind and unbind appears in history. No copy action places a field value, pairing code or token on the clipboard.
- [ ] [FR-12] [NFR-5] The Chromium and Firefox builds each pass the fill suite against a real desktop session. For each browser the positive-control leak test in [DES-BROWSER] passes. Two builds of one commit are byte-identical.
- [ ] [NFR-3] [NFR-4] With local access disabled, existing open, edit, save and lock behaviour is unchanged. Each OS and architecture is recorded as qualified, gated off or untested.
- [ ] [FR-13] [FR-14] [FR-16] [NFR-6] From a clean profile the maintainer connects two projects and a browser using only what the screens, the CLI and the popup say. Each screen matches [DES-SCREENS] and no state lacks a next step.
- [ ] [FR-15] Golden-file tests cover every CLI state. `--json` output parses as one document in every state with the two streams captured apart.
- [ ] [FR-17] Five projects with five clients each hold a pending request at once and are answered independently. No binding crosses a folder or environment.
- [ ] [FR-18] Each of the five lifetime options creates a grant that ends on time. A custom time outside 5 minutes to 12 hours is refused. With the vault locked, a grant marked to keep working serves its exact plan and nothing else is served, and an unmarked grant has ended. A grant matches only its exact plan, ends at every listed event and leaves no state on disk. Each use is in history. A failed history write refuses the use.

### Non-Goals (Out of Scope)

- Remote approval and unattended access to a personal vault. A grant that survives lock or restart, covers more than one exact plan, or is created without a person's action at the desktop. [FR-18] defines the only grant in this sprint.
- An MCP server or any tool-specific adapter. The CLI is the only terminal client.
- Deployment triggers, provider writes and general credential proxying.
- Scrubbing or redacting child output. The prompt states that the approved child can read and print its values.
- TOTP codes, attachments, history versions and any vault write.
- Safari and mobile browsers, which wait on Open Question 8. Automatic form submission and subdomain matching.
- Qualification of browsers other than Chrome and Firefox on the desktop. Other Chromium-family browsers load the same build and are recorded as untested.
- Requester identification beyond a client label, risk tiers and denial cooldowns. MCP, credential proxies, reusable grants, signed audit checkpoints, unattended sign-in, mobile autofill and sync remain backlog items.
- Publishing the extension to a browser store.
- Biometric approval and verification of a caller's program identity or code signature.

### Open Questions

Each question has a proposed default that the tasks follow. Phase 0 supplies the evidence for maintainer decisions at G0, with the final browser inclusion decision reserved for G3. A disproved default returns the affected section to Draft.

| # | Question | Status | Blocking | Resolution |
| --- | --- | --- | --- | --- |
| 1 | Who starts the child for `run`: the CLI, which keeps the terminal and signals of the caller, or the desktop, which keeps values out of the CLI and enforces the executable? | Open | No | Proposed: the CLI starts it after the desktop releases the approved values. Task 0.3 tests this on each OS. |
| 2 | Which platforms must be qualified to close the sprint? | Resolved | No | macOS arm64 only. The maintainer confirmed this on 2026-12-10. Every other target is gated off under [NFR-4]. |
| 3 | Should browser fill move to its own sprint? | Open | No | Proposed: keep it here as the last lane. Decide at gate G3. Tasks 0.4 and 4.4 and the browser rows of 5.1 and 5.3 move together. |
| 4 | Where does the history live, and does SQLite join the dependency set? | Resolved | No | An append-only journal file. SQLite is not a dependency. See [DES-WIRE]. |
| 5 | How does a `workflow_status` binding obtain the numeric repository and workflow IDs without an unapproved network request? | Open | No | Proposed: the user enters owner, repository and workflow file name. The first approved lookup pins the numeric IDs. A later mismatch returns `binding_changed`. |
| 6 | How is the development extension identified? | Open | No | Proposed: an unpacked build with a pinned manifest key and fixed ID. Store publication is a later decision. |
| 7 | Can the CLI reach the endpoint from inside the sandboxed shells of the target coding tools? | Open | No | Task 0.1 records the result per tool. The CLI reports `desktop unavailable` and fails closed where it cannot. Research on 2026-12-11 reports that two widely used coding tools block Unix sockets in the home folder when their sandbox is on, unless the path is allowlisted. Task 6.5 adds the allowlist hint to the `desktop unavailable` message, and task 6.7 records the result per tool. |
| 8 | How does a Safari build ship? Safari loads a web extension only from inside a signed app, and its native messages go to that app's extension handler, not to a registered host. | Open | No | Proposed: defer Safari until distribution signing is decided. The browser research for this sprint confirms Safari 18.4 as the floor for a Developer ID build and for document targeting. It also finds that Safari's extension process cannot reach a socket in the home folder and that an unsigned desktop cannot take part, so the WXT source tree covers only the web files of a Safari target. |
| 9 | Does Firefox need its own extension identifier and native host manifest? | Resolved | No | Yes. A fixed Gecko identifier, a separate manifest that lists it, a data-collection declaration and no manifest key. Firefox passes the manifest path first and the identifier second, so the host's caller check changes. Source: the browser research for this sprint. Task 6.6 confirms against a real Firefox. |
| 10 | May an environment be marked so that it always asks? | Open | No | Proposed: yes, as a per-environment switch that removes the timed action from its cards. Task 7.4 adds it only if the maintainer confirms; without it every environment offers both actions. |
| 11 | Which Firefox distribution channel is used? Firefox installs only signed extensions, and both the listed and the self-distributed channel need a source upload that the reviewer rebuilds. | Resolved | No | Development builds load as temporary add-ons in this sprint. The maintainer confirmed this on 2026-12-11. The signed channel is decided with store publication. |
| 12 | Is a pre-1.0 build tool with one principal maintainer acceptable in a credential path? | Resolved | No | Yes. The maintainer chose WXT on 2026-12-11, citing its adoption. [NFR-5] and exact pins apply, and task 6.6 records the dependency count. |
| 13 | Are the lifetime options, the 12-hour ceiling and the use limit right, and is eight active grants enough for five projects? | Open | No | Proposed: 15 minutes, 30 minutes, 1 hour, 4 hours and custom up to 12 hours, with 100 uses for each 15 minutes of lifetime. The ceiling covers a working day of unattended agent work and matches the hard limit that comparable tools use. The values are constants in one module. Task 7.8 records whether the maintainer hit them. |
| 14 | Should a grant tolerate changing arguments, such as a test filter? | Open | No | Proposed: no. Exact arguments keep the approval meaningful. A person who needs variation approves each plan once; eight grants cover eight plans. |
| 15 | A grant ends when the vault locks, and the default idle lock is 5 minutes without input in the desktop. May a long grant outlast the lock? | Resolved | No | Yes, by opt-in at approval. The maintainer decided on 2026-12-12 that the vault lock is never deferred. A grant marked to keep working holds only its own bound values apart from the vault, for at most 12 hours. See [DES-GRANT]. |

### Dependencies

- Application baseline `7b7699d` or a descendant that contains Sprint 08.
- Maintainer approval of each new dependency selected in Phase 0: local IPC, store and HTTP client. The workspace already declares serialization and other dependencies. It has no direct local-broker transport, policy store or HTTP client selected for these workflows.
- An update to `docs/security/threat-model.md` in the application repository before release.
- A GUI-capable machine per target OS for attended qualification.
- A dedicated read-only GitHub test credential and a known repository, workflow and commit for the one live lookup.
- Maintainer approval of the extension toolchain: Node, TypeScript and WXT as build-time dependencies only. Nothing from it ships in the desktop or CLI.
- The build remains unsigned. Peer checks establish the same OS user, not a program's publisher.

<!-- SPRINT-SECTION-END: SPEC -->

<!-- SPRINT-SECTION-START: DESIGN -->

## 2. Design

### [DES-ARCH] Change map

Baseline `7b7699d`. Paths below refer to the application repository. **Existing** identifies an integration point to edit. **New** identifies a proposed implementation unit. Keep the existing Cargo default member and the `oxidevault` desktop binary.

| Ownership | Existing integration point | Proposed change |
| --- | --- | --- |
| CLI and protocol | Workspace `Cargo.toml` | **New** `crates/oxidevault-cli/` for argument parsing, terminal I/O and exit codes, with one source file per command (`check`, `check_online`, `pair`, `run`, `agent`). **New** `crates/oxidevault-access/` for the template parser, typed requests, bounded framing and local client transport. Both build headlessly. |
| Desktop foreground | `crates/oxidevault-app/src/app.rs`, `OxideVault::watch_screen`, `check_idle`; `shell.rs`, `dialogs.rs` | **New** `access/{mod,ui,policy,store,broker,readiness,registration}.rs` under the app. The root view owns the broker for the window lifetime. Render approval, bindings and recent activity in the existing GPUI shell. |
| Vault reads | `session.rs`, `Session::execute`, `start_save`, `save_recovery_copy`, `upgrade_format`, `leave`; core `service.rs` and `entries.rs` | Add narrow read-only accessors for eligible entry fields and candidate login summaries. Validate recycle-bin membership and expiry. The core accepts entry/field identifiers only. It never interprets requests, origins or permissions. |
| Side effects | Desktop `access/` | **New** `launch.rs` prepares and releases an approved environment to the terminal client, `github.rs` makes approved requests and `fill.rs` matches and releases a selected login. Each accepts a prepared operation from the broker. The terminal receives the approved run values, the provider adapter keeps its token in the desktop, and the browser receives the selected fields through its host. |
| Browser | Application packaging scripts | **New** `extensions/browser/` for MV3 worker and isolated fill code, and `crates/oxidevault-native-host/` for the stdio bridge. It uses the client transport, with a separate browser capability. |

The dependency direction is `CLI / native host → access`, `desktop → access + core`. Only the desktop process has both a live vault session and the authority to dispatch. First integration gate: inspect `cargo tree -p oxidevault-cli` and `cargo tree -p oxidevault-native-host` for KDBX or GPUI dependencies, and build the core alone.

### [DES-TEMPLATE] CLI contract and first developer walkthrough

Run commands in the project root. Read exactly `.env.oxidevault` there and use its canonical directory as project identity. V1 grammar is UTF-8 lines, blank lines, full-line `#` comments and `KEY=value`; split on the first `=`. Keys and aliases match `[A-Za-z_][A-Za-z0-9_]*`. A value is either literal text or one whole `{{alias}}`. Preserve literal spaces, `#` and additional `=` characters. Accept LF and CRLF. Reject duplicate keys, malformed or embedded references, NUL, and platform key collisions. Values obtained from KDBX are opaque. Limit the template to 64 KiB and 128 assignments before parsing.

```dotenv
APP_PORT=8080
GITHUB_TOKEN={{ci_read_token}}
```

| Invocation and state | Example observable result | Status |
| --- | --- | --- |
| `oxidevault-cli check --offline` in CI | `syntax: valid; bindings: unchecked; required: ci_read_token`. No IPC or network. | 0 |
| `oxidevault-cli check` when readiness cannot be asked | `syntax: valid; bindings: unchecked (<reason>)`, with `desktop unavailable` for an absent endpoint, `unpaired` for enrollment failure, or a detailed state from an authenticated reply | 0 for syntax only |
| `oxidevault-cli check` with paired client and unlocked vault | `ci_read_token: missing` or `ci_read_token: ready`. Never read the field value to answer a readiness query. | 3 if missing, otherwise 0 |
| `oxidevault-cli run -- cargo test` | Approval shows canonical project, executable, arguments, `APP_PORT` and `GITHUB_TOKEN ← ci_read_token`. Start once on Allow. | The child's own status |
| `oxidevault-cli agent workflow-status --binding ci_status --ref <full-sha>` | Separate read-only grant; e.g. `{"status":"completed","conclusion":"failure","failed_job":"windows-tests"}` | 0 for a valid lookup, including a failing build |

Status 0 means the command completed; a syntax-valid `check` with unchecked bindings is still 0. Reserve CLI-generated exits 2 for invalid input, including a malformed template, 3 for unavailable bindings/session, 4 for denied/cancelled/expired and 5 for transport, launch or provider failure. On Unix the CLI replaces itself with the child, so the caller observes the child's own status and signals. On Windows the CLI waits and returns the child's status. Child statuses may overlap CLI statuses; a prefixed CLI diagnostic identifies a pre-launch error. `run` and `workflow-status` always fail closed with status 3 when the desktop is unavailable, unpaired, locked, disabled or suspended. A coding tool's sandbox that blocks the endpoint produces the same `desktop unavailable` result. Binding names for both purposes use the alias grammar, so `ci_status` is valid and `ci-status` is not.

### [DES-SESSION] Approval lifecycle and desktop interaction

1. Open **Vault → Local access** on the unlocked desktop. Enable access for this vault, select **Pair terminal**, and open the CLI pairing command. Complete a one-time local pairing. A pair belongs to this desktop installation and OS user and carries a user-given label; the per-vault switch decides whether that pair can reach a vault. Disabling access cancels that vault's pending requests and stops its listener.
2. In **Bindings**, choose the project folder, alias and intended use. Select the entry and field in the desktop picker. For a `workflow_status` binding such as `ci_status`, also enter the repository owner, name and workflow file name. The project file supplies names only. A vault switch or project move requires selecting the corresponding scope again.
3. The desktop receives a request on a bounded channel. A GPUI foreground handler reads the current `Screen` and `Session`, checks scope and computes a display summary. The listener holds no session entity across waits. An existing save, unlock or unsaved-edit dialog takes precedence and returns `busy` to the client. External requests never focus the window or count as input.
4. Show **Deny** and **Allow once**. Default to Deny and disable duplicate clicks. Pending prompts form one first-in, first-out queue and only the head is actionable. Before enqueue or notification, the desktop broker atomically reserves a slot by authenticated pair ID. Both queued and visible prompts occupy it. A second prompt from that pair returns `busy`; a different pair can queue while capacity remains. Release the slot when the decision commits, or on denial, expiry, cancellation, disconnect, lock or revocation. Cleanup is scoped to the request that owns the slot, including when an old connection closes late. Bound queue residence to 60 seconds and separately limit the visible prompt to 60 seconds using a monotonic clock. Display the matched pair, project, recipient and effective operation from trusted state. Escape, window close, disconnect and timeout cancel. An argument may contain sensitive text; show escaped arguments locally and omit them from history.
5. On Allow, commit an audit intent, **then recheck** the session, request, binding, deadline and connection. Consume the one-use grant at dispatch. Report the terminal result or `delivery_unknown`. Do not retry automatically after an uncertain dispatch.

| Lifecycle event | Hook at the baseline | Required transition |
| --- | --- | --- |
| Unlock / lock / switch | `OxideVault::watch_screen` creates a new `Session`; `Session::leave` takes and locks its service before emitting `SessionEvent` | Invalidate the old epoch before releasing the service. Give each unlock a new epoch. A late response from an old epoch cannot reach the next client/session. |
| Save, recovery or upgrade | `Session` temporarily takes `Option<VaultService>` on the background path; `Session::is_busy` reports save/upgrade | Freeze incoming operations and cancel undelivered plans at handoff, including save-then-leave. Reopening access requires a fresh request. Never open a second copy of the file. |
| Idle, including a dirty editor | `app.rs::check_idle` runs every ten seconds; `idle.rs::Activity::is_idle` can also be called synchronously | Check the monotonic deadline at intake and final dispatch, before a click can refresh activity. Latch external access suspended when it elapses, even when dirty edits keep the editor open. Explicit **Resume local access** reopens the gate. |
| Binding edit, vault mutation, revocation or disconnect | New broker generation plus existing `Session::revision` and scoped peer connection | Cancel matching pending work. Re-resolve eligible fields against current state at release. A connection closing after dispatch cannot retract bytes already delivered. |

#### Dispatch ordering

```text
Terminal       IPC worker           Desktop foreground         Audit store       Recipient
   | request ------>| validated plan ------>|                       |                |
   |                |                      | show Allow / Deny     |                |
   |                |                      | Allow -> persist ---->|                |
   |                |                      |<------- intent durable|                |
   |                |                      | final scope/idle check|                |
   |                |                      | consume + hand off ------------------->|
   |<---------------|<---------------------| result / cancellation |                |
```

Serialize grant consumption and the irrevocable handoff against lock/revoke using the same short-lived gate. A worker waiting for I/O capacity has no authority to dispatch later without that gate. Mark the operation committed when it transfers to the recipient-specific executor. Lock cancels uncommitted work and signals committed handlers to stop where possible. Do not promise to recall a spawned process, bytes handed to the network stack or credentials delivered to a browser. In-flight results must still match the original connection and epoch. Persist intent before any potentially secret-bearing reply. A receipt acknowledgement finalizes disclosure; it cannot be a prerequisite for the reply it acknowledges. Missing acknowledgement means unknown receipt. A failure after confirmed receipt adds an execution or fill observation and never erases disclosure.

#### Proposed one-use gate

This standalone Rust example illustrates only the local one-use predicate. The production broker must atomically consume the server-owned prepared operation under the same gate as handoff; a boolean cannot authorize work on a background queue. The example exercises the final decision after successful authentication, binding lookup, and audit intent. In production the session owner stores the pending request and prepared payload together. An epoch covers the vault, binding and access-policy changes. `tick` is a monotonic clock value. A worker never receives a reusable approval flag.

```rust
#[derive(Clone, Copy, PartialEq, Eq)]
struct Scope { peer: u64, request: u64, epoch: u64 }

struct Grant { scope: Scope, expires: u64 }

fn take_once(pending: &mut Option<Grant>, caller: Scope, tick: u64) -> bool {
    let Some(grant) = pending.as_ref() else { return false };
    if grant.scope != caller { return false; }
    let valid = tick < grant.expires;
    pending.take();
    valid
}

#[test]
fn rejects_cross_peer_replay_and_exact_expiry() {
    let a = Scope { peer: 1, request: 8, epoch: 3 };
    let fresh = || Some(Grant { scope: a, expires: 100 });
    let mut pending = fresh();
    assert!(!take_once(&mut pending, Scope { peer: 2, ..a }, 99));
    assert!(!take_once(&mut pending, Scope { epoch: 4, ..a }, 99));
    assert!(take_once(&mut pending, a, 99));
    assert!(!take_once(&mut pending, a, 99));
    assert!(!take_once(&mut fresh(), a, 100));
}
```

### [DES-WIRE] Pairing, storage and dispatch contract

| Item | V1 contract |
| --- | --- |
| Local endpoint | Owner-only Unix runtime directory (0700) and socket (0600), or local-only Windows named pipe with an explicit current-user DACL and remote clients rejected. Verify peer identity and matching privilege level via reviewed OS APIs. Refuse ambiguous peers. A second desktop instance cannot unlink or replace a live endpoint. No TCP listener. |
| Enrollment | User opens a two-minute pairing window in the desktop for one role. `oxidevault-cli pair` or the browser action connects; show the same random comparison code at both ends. On user confirmation, issue an OS-random 256-bit bearer to that connection. Store only its digest and role on the desktop. The CLI stores its bearer in an owner-only file (0600, or a current-user ACL on Windows) under the user's configuration directory, because an unsigned build cannot rely on keychain access groups. Show the browser comparison code in an extension-owned pairing view. Bind one enrollment candidate to one role and connection per pairing window. Restrict extension-local storage to trusted contexts before saving the browser-profile-specific bearer. Revoke discards its authority. OS account or pairing identity does not authenticate the name of an editor. |
| Scope store | Versioned local records outside the KDBX and project directory. Bindings contain canonical vault path plus root group identity, canonical project path, alias, entry ID, field selector, purpose, permitted destination and revision. Bind run aliases separately from workflow aliases. Reject unknown versions, missing entries and replacement vaults. Atomic updates with restrictive permissions; a failed write leaves the previous binding active. |
| Frames | Local IPC v1: 4-byte little-endian byte length then UTF-8 JSON. Reject zero or over-64-KiB lengths before allocating. Apply the 64-KiB cap to the complete encoded response too. Preflight its size before consuming approval or sending any bytes; return `result_too_large` without partial release. Keep secret buffers short-lived. One outstanding operation per connection, one pending approval per authenticated pair across connections and eight pending approvals per desktop, 60-second approval deadline. Version or capability mismatch closes the request. The native host translates Chromium's native-endian framing separately. |
| Routing | First messages establish version, peer and role. Terminal permits `check_bindings`, `launch`, `workflow_status`; browser permits `prepare_fill`, `redeem_fill`, `fill_ack`. Only the authenticated browser role can redeem a fill ticket. A terminal cannot invoke fill or receive a browser response. The terminal success responses carry metadata, operation results or, for `launch`, the approved environment values for one use. |
| Recovery | Store a bounded local transaction log with request ID, pair ID, operation, redacted scope, timestamp and outcome. Persist intent before side effects, record recipient receipt separately from downstream execution or DOM outcome. A partial write is a possible disclosure. An unmatched intent becomes unknown on restart. Reject replay and never reconstruct a runnable grant from the log. Rotate completed history to 500 records; retain unresolved intents until classified. Storage failure before dispatch yields zero side effects. |

Resolved by task 0.2 and the store review: an append-only journal file, `policy.log`, in the desktop's user-private local access directory. Each line is one complete state as JSON: pairs (identifier, role, label and token digest), bindings and history events. A write appends a line and syncs it before the change is reported. On open, a torn final line is truncated. The journal is compacted through a temporary file and an atomic rename when it passes 2 MiB. The file is opened without following links, must be owned by the user with mode `0600` and a single hard link, and is held under an exclusive lock on `policy.lock` so that a second desktop process is refused. When the journal cannot be written, the store fails closed and no request is approved. Revision 1.5 adds an optional environment to a binding and history records for administrative actions; a journal written before 1.5 loads with every binding in the default environment.

These rules are unchanged from the earlier proposal. Request identifiers inside the store are process-wide and random, while wire identifiers are scoped to their connection. One store owner serialises updates. The intent is committed durably before any handoff. Peer checks on both sides precede sending bearer material. User-private files do not defend against software already controlling the same OS account.

Tasks 0.1 and 0.2 run before the transport and storage dependencies are chosen. They compile a headless two-process probe under the workspace’s `unsafe_code = "forbid"` policy and demonstrate peer checks in both directions, Windows local-only pipe ACLs, and a crash-safe intent commit. Prefer reviewed library APIs that expose these operations safely. Pin selected versions in Cargo.lock, record required features/licenses in the implementation review, and disable an unsupported transport until its proof passes.

Terminal requests name a project directory. The desktop independently canonicalises it, requires an exact registered project for this vault, and selects the binding by project, alias and purpose. This selects scope and does not prove caller identity. For `check_bindings`, re-read the template there and restrict answers to declared aliases. Two projects can bind the same name differently. Never fall back to a global lookup.

Example request after pairing and authentication, followed by its terminal response. The request ID is unique within its authenticated connection. The server selects the destination from the local binding; neither a URL nor a field selector is accepted here.

```json
{"v":1,"id":"r17","op":"workflow_status","project":"/example/demo","binding":"ci_status","ref":"0123456789abcdef0123456789abcdef01234567"}
```

```json
{"v":1,"id":"r17","kind":"result","status":"completed","conclusion":"failure","failed_job":"windows-tests"}
```

Use typed protocol variants with strict field decoding. Return stable codes such as `unpaired`, `wrong_capability`, `busy`, `locked`, `suspended`, `disabled`, `missing_binding`, `binding_changed`, `plan_changed`, `denied`, `cancelled`, `expired`, `unavailable` and `delivery_unknown`. Task 1.2 freezes the complete list and its exit-status mapping. Keep server-side paths, provider bodies, bearer material and secret values out of error serialization. Model state as `received → pending → committed → delivered/failed/unknown`. Denied, cancelled and expired are terminal before dispatch. Record separate IDs for each independently retryable user request.

### [DES-RUN] Running an approved child

The CLI starts the child. The desktop decides whether to release values and records the decision. This is the proposed default pending task 0.3.

1. The CLI resolves the executable to an absolute path with its own search path and submits the canonical project, that path and the argument vector. Require Unicode arguments for this JSON wire version and reject lossy conversion before the prompt. Programs that need a shell must name the interpreter explicitly.
2. The **desktop** independently re-reads the template under that project root and rejects forbidden template keys, including platform case aliases, before queuing a prompt or reading protected fields. The CLI applies the same parser and key rules as an early check. The desktop then freezes a plan. Bind approval to the template digest, working directory, executable path and file identity, argv and referenced binding revisions.
3. On Allow, the desktop rechecks the template digest, executable identity and bindings, consumes the grant and writes one `launch` result that carries the literal and resolved values for the template's keys. A changed plan returns `plan_changed` and requires fresh approval.
4. The CLI clears the child environment. On macOS its baseline is a fixed `PATH=/usr/bin:/bin:/usr/sbin:/sbin` for subprocesses and an explicit allowlist of caller keys (`HOME`, `TMPDIR`, `TERM`, `LANG`, `LC_ALL` and `LC_CTYPE`, when present). The executable itself was resolved before approval. Apply the approved template assignments last. Both parsers reject template attempts to set `PATH`, `LD_PRELOAD`, `LD_LIBRARY_PATH`, any `DYLD_` key, `NODE_OPTIONS`, `BASH_ENV`, `ENV`, `PYTHONPATH`, `PYTHONSTARTUP` or `GIT_SSH_COMMAND`, using platform key comparison. On Windows also reserve `SystemRoot`, `PATHEXT` and `ComSpec`. Each additional OS needs its own documented and tested baseline before enabling launch. Build this map for the child only.
5. The official CLI acknowledges receipt, rechecks the canonical working directory and executable identity, then attempts the frozen argv once. On mismatch drop the values and report `plan_changed`. A pathname-based exec cannot guarantee immutable code or dependencies. On Unix it replaces itself with the child, so the terminal, signals and exit status belong to the child and the CLI's copy of the values is discarded. On Windows use the inherited console and propagate the child's exit status. Task 0.3 must demonstrate that the child receives Ctrl-C normally and that the wrapper survives long enough to report the exit.
6. The desktop records `delivered` on acknowledgement. This confirms receipt of the values, not a successful spawn. An optional `launch_failed` observation cannot erase that disclosure. Missing `launch_ack` leaves receipt `unknown` and must never trigger retransmission. A successful Unix exec cannot acknowledge post-exec success.

```rust
// Proposed run.rs boundary on Unix. `exec` returns only on failure.
fn start(plan: &ReleasedLaunch) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    std::process::Command::new(&plan.executable)
        .current_dir(&plan.cwd)
        .args(&plan.argv)
        .env_clear()
        .envs(platform_baseline())
        .envs(&plan.template_env)
        .exec()
}
```

Limits to state in the prompt and the threat model. The desktop verifies the plan it approves, but the CLI performs the start: a modified client that holds the pair bearer can obtain approved values and start something else. An approval therefore means "release these values to this terminal pair for this project and stated command". Interpreters can execute mutable project code. A started child and its descendants may retain values. V1 does not scrub output. Cancelling before release starts nothing; after release the child belongs to the caller's terminal. History excludes argv, literals and child output.

### [DES-GITHUB] Looking up one workflow run

For `workflow-status`, use a locally bound owner, repository name, workflow file name, read-only credential and an exact 40-hex revision. Binding creation makes no network request. Pin both IDs only after a validated nonempty response for the requested target. An empty response leaves the binding unpinned. Commit both IDs atomically against the unchanged binding revision. Conflicting concurrent first-use results fail closed. Every later lookup requires the same IDs and otherwise returns `binding_changed` without a result. Use a production client with normal TLS verification, fixed `api.github.com`, GET-only routes, no ambient CLI authentication, no redirect following and no caller-supplied URL. A private test transport supplies deterministic responses. Inspect the synthetic auth header only in memory.

1. After approval send `GET /repos/{owner}/{repo}/actions/workflows/{workflow_id}/runs?head_sha={sha}&per_page=100`. Use the validated workflow file name on first use and its pinned ID thereafter. Build paths from validated single segments. Verify canonical repository identity, workflow path and exact head SHA before pinning. Verify both numeric IDs on later requests. Choose the highest run number, then attempt and run ID. Cap pagination at five pages. Return `incomplete` if an unvisited page could change the result.
2. For a failing completed run only, fetch `GET /repos/{owner}/{repo}/actions/runs/{id}/attempts/{attempt}/jobs`. Check scope/epoch before each outbound call. Select the lowest job ID with conclusion `failure` across the bounded pages. Return a capped printable name; omit the name if it contains the credential. The jobs response can include steps; discard these fields and never request logs. Return `incomplete` if the jobs-page cap prevents a definitive selection. A run in progress returns a null conclusion and no failed job.
3. Bound per-request time to 10 seconds and decoded body to 1 MiB per page. Return `no_run` for a successful empty result, `not_found_or_inaccessible` for 404, `authentication_failed` for 401, `permission_denied` for an explicit access refusal, `rate_limited` for exhausted limits and `provider_unavailable` for timeout or server failure. No automatic retry while an approval is live. A failed build is a valid lookup result.

### [DES-BROWSER] Filling one document

| Stage | Actor and message | Verification or user-visible result |
| --- | --- | --- |
| Pair | Desktop **Pair browser** → extension action → `connectNative` → native host → local broker | Fixed extension ID in `allowed_origins`, peer check and separate browser enrollment. Manifest requests `activeTab`, `scripting`, `nativeMessaging` and protected extension storage; site access starts with the user gesture. |
| Prepare | MV3 worker probes frame 0 in the isolated world using `scripting.executeScript`. Capture browser-issued `tabId` and `InjectionResult.documentId`, effective HTTPS origin and a per-request nonce. `prepare_fill` sends metadata only. | Probe identifies one visible eligible login form and retains its actual form and field nodes in that document for this request. Freeze the exact fully resolved same-origin form action at prepare time. Refuse insecure origins, ambiguous controls, frames, signup or password-change forms. |
| Select | Desktop searches active login summaries by exact canonical scheme, host and effective port, with no subdomain or registrable-domain matching. User selects an entry and approves. | Desktop alone sees the candidate list. Show origin, selected entry and fields. Recheck eligibility and selected entry URL before release. Return an opaque short-lived ticket bound to the pair, session, tab, document and action. |
| Redeem | Worker rechecks active tab and document and sends `redeem_fill`. Desktop consumes ticket once. Worker targets the original document ID with the selected fields. | Immediately before writing, recheck the active top-level document, origin, nonce, original connected, visible, writable controls, form ownership and exact action URL. A same-origin action change also cancels. Fill once and dispatch input/change events. Never submit. Drop all references to field values after the write. |
| Finish | `fill_ack` reports receipt and a separate DOM outcome: `filled`, `cancelled_before_write` or `unknown` if any write may have occurred. Disconnect before acknowledgement leaves receipt unknown. | A same-origin reload has a new document ID. It must cancel even if `activeTab` still applies. The webpage receives the selected fields on successful fill; extension storage and history never retain them. |

```javascript
// Worker-side delivery. applyToPreparedForm repeats the DOM checks inside the page.
const target = {tabId: prepared.tabId, documentIds: [prepared.documentId]};
const [reply] = await chrome.scripting.executeScript({
  target, world: "ISOLATED", func: applyToPreparedForm,
  args: [prepared.nonce, prepared.origin, login.username, login.password],
});
return reply?.result === "filled" ? "filled"
  : reply?.result === "cancelled_before_write" ? "cancelled_before_write" : "unknown";
```

A thrown injection error after release goes through the acknowledgement/unknown path. Run one persistent native port per pending action. The host validates length before allocation and writes only native-message frames to stdout. Loss of the worker, tab or host cancels pending requests.

**Browser leak test.** For each built browser target, drive the installed native host and real desktop against a local HTTPS fixture. Use distinct synthetic username and password markers per case. After Allow, verify both values reached only the selected controls in the fixture and the form was never submitted. After Deny or top-level navigation during approval, verify no field was filled. Inspect page and extension consoles, visible page text and URL, extension storage, CLI/host diagnostics and desktop access history. Check raw, URL-encoded and Base64 forms using markers whose representations differ. The browser harness scans in memory. A positive control plants each representation in a synthetic capture for each collector and must trigger detection; a disconnected collector fails the test. Record surface, scenario and pass/fail only. This checks accidental disclosure on the named surfaces; page scripts at an approved origin can still read a filled field.

### [DES-RELEASE] Installer, portable and test entry points

| Package or check | Implementation | Passing observation |
| --- | --- | --- |
| macOS | Extend `scripts/mac-bundle.rs` to build and stage the desktop, CLI and native host; merge each helper with `lipo` in the Universal product before signing. Provide the CLI's installed path and an explicit terminal setup action. | Run the installed CLI, inspect all three Mach-O slice sets and observe Chromium discover the helper from its absolute manifest path. |
| Linux | Extend `scripts/package-desktop.rs` for the `.deb` and portable archive, including executable permissions and native library checks. Install the CLI in the package's executable path. | From a fresh user profile run `oxidevault-cli check --offline`, register browser access, complete a handshake, remove registration and uninstall. Report x64 and ARM results separately. |
| Windows | Extend Inno Setup and the portable archive alongside the Rust packager. Stage separate console CLI and native host executables. Write a per-user Chromium native-host registry value pointing at the manifest after opt-in. | Run the installed CLI from a fresh terminal, exercise named-pipe access, then verify browser discovery and uninstall cleanup. Smoke the portable archive under a path containing spaces. |
| Portable / multiple installs | Add a registration/repair/remove action to **Vault → Local access**. Derive absolute paths from the current installation. Persist an ownership marker and compare target paths before removing a manifest or registry value. | Move the portable directory: CLI check still works; the desktop offers repair for the stale browser registration. After repair, perform a fill. Unregister an older installation without deleting a newer one's registration. |
| Regressions and rollback | External access defaults off. Disable stops the listener, closes pending requests and invalidates grants. Keep policy data versioned outside vault and ordinary preferences. | With external access disabled, open, edit, save, reopen and lock the test vault through existing screens. A failed host install leaves desktop and terminal-only validation usable. |

#### Developer test harness

1. Build the three public binaries into one checkout-specific Cargo target directory. For automated E2E, an **app-owned GPUI test** opens a disposable vault, registers an isolated endpoint and drives **the same approval controls used by the application**. From that test, spawn the built CLI under a clean environment; poll the UI executor while reading its pipes. Resolve the CLI path from the test runner's explicit artifact directory. No test IPC method may simulate an approval in the release binary.
2. The synthetic child verifies the expected marker internally, writes a sentinel and prints only pass/fail. The provider fixture records method, route and request count; it checks the auth header in memory. Use a controllable barrier before dispatch and after side effect to distinguish cancelled from unknown delivery.
3. On a GUI-capable runner, drive a fresh Chromium profile, actual browser toolbar gesture or shortcut, actual registered host and desktop consent with platform UI automation. Use only a temporary test CA, disposable profile and synthetic vault. Record a witnessed gesture separately if the runner lacks desktop automation. Browser/mock DOM tests alone cannot pass this gate.

Proposed integration gate, run from the future application worktree after implementing the targets. Use `CARGO_TARGET_DIR` for that checkout. `launch_e2e` lives in the desktop crate so the user-facing CLI stays free of GPUI test dependencies.

```sh
cargo build --locked -p oxidevault-cli -p oxidevault-app -p oxidevault-native-host
cargo test --locked -p oxidevault-access --test protocol
cargo test --locked -p oxidevault-access --test local_transport
cargo test --locked -p oxidevault-cli --test check
cargo test --locked -p oxidevault-core --test access_projection
cargo test --locked -p oxidevault-app --test local_access_store
cargo test --locked -p oxidevault-app --test local_access_ui
cargo test --locked -p oxidevault-app --test check_e2e
cargo test --locked -p oxidevault-app --test launch_e2e
cargo test --locked -p oxidevault-app --test workflow_status
cargo test --locked -p oxidevault-app --test fill_broker
cargo test --locked -p oxidevault-native-host
scripts/check.rs
```

Technical references: [GitHub workflow runs](https://docs.github.com/en/rest/actions/workflow-runs#list-workflow-runs-for-a-workflow), [attempt-specific jobs](https://docs.github.com/en/rest/actions/workflow-jobs#list-jobs-for-a-workflow-run-attempt), [Chromium document targeting](https://developer.chrome.com/docs/extensions/reference/api/scripting) and [native-host registration](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging).

### [DES-FLOW] Project-first setup and the local access screen

Setup follows the question the user has: what does this project need?

1. The user names a project folder. In the desktop this is a folder picker. From a terminal, `setup` sends a `show_project` request that carries the canonical folder path and the environment name, and nothing else.
2. For a folder that has no binding yet, the desktop shows the path and asks **Add this project?** before it reads the template. A paired client therefore cannot make the desktop parse a file at a path the user has not seen.
3. The desktop parses the template with the bounded parser from [DES-TEMPLATE] and lists each alias with its environment key and state.
4. Selecting an alias opens a picker: a search over entry titles in the open vault, then the eligible fields of the chosen entry, then the purpose. Saving returns to the list.
5. When every alias is ready, the screen shows the `run` line for the project with a copy action.

`show_project` needs a terminal pair, releases nothing and is answered with `shown`, `busy` or a terminal state from [DES-WIRE]. It raises the notification from [FR-11] and does not take focus. If confirming a new folder requires a prompt, it uses the same pair slot as other approvals. Readiness polling and acknowledgements do not consume a slot.

The screen has these areas:

| Area | Content |
| --- | --- |
| Status | Off, enabled or suspended for this vault, with one primary action. |
| Pending requests | Always above the tabs. One card per request with the remaining time. |
| Projects | One row per project folder and environment with a ready count. A row opens its alias list. |
| Clients | Terminal and browser pairs with label and creation time. Revoke asks for confirmation. |
| Browser | Registration state and repair, per browser. |
| Activity | History with outcome and an operation filter. |

An empty area says what to do next and offers the copy action for it. The first-run state is a three-step guide: enable, pair, add a project.

Copy actions cover the pair command, the `setup` and `run` lines and a template line for an alias. A field value, a pairing code and a pair token never have one. Comparing the code by eye in both windows is the pairing check.

The approval card leads with the program and arguments, then the project and environment, then each released value by entry title and field name. Literal keys collapse behind a count. **Allow once** is disabled for 500 ms after the card appears, so a click aimed elsewhere cannot approve a request that has just arrived.

### [DES-GUIDE] CLI guidance

`status` is `check` plus the reachability facts, in a fixed order: desktop, access, vault, pair, then each alias. `--json` emits one object with the same facts and stable key names. `setup` runs `check`, pairs when the terminal is unpaired, sends `show_project`, then polls `check_bindings` until every alias is ready or the user interrupts.

Guidance goes to stderr. Results that a tool parses go to stdout. Each terminal state maps to one next step:

| State | The message adds |
| --- | --- |
| `unpaired` | Run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`. |
| `missing binding` | The alias names, and that they are bound under this project in the desktop. |
| `desktop unavailable` | Open OxideVault and enable local access for the vault. If the command runs inside a coding tool's sandbox, allow the local access socket path in that tool's settings; the message prints the path. |
| `locked`, `suspended`, `disabled` | Unlock the vault, or resume or enable local access in the desktop. |
| `expired` | The request timed out after 60 seconds. Run it again and answer in the desktop. |
| `plan changed`, `binding changed` | That the project or binding changed since the request, and that a new approval is needed. |

While waiting for a decision the CLI prints `Waiting for approval in OxideVault (60 s)…` once. When stderr is not a terminal the same line is printed without control characters, so a coding tool's log shows why the command is paused.

### [DES-ENV] Environments

An environment selects a template file and scopes bindings. `--env staging` reads `.env.oxidevault.staging`; the name is validated against the [FR-10] pattern before it touches a path. Requests carry the environment name, and an absent name means the default template.

A binding's identity becomes vault, project, environment, alias and purpose kind. The approved plan from [DES-RUN] includes the environment, so the template digest, the bindings and the prompt all belong to one environment. The Projects area lists each environment of a folder as its own row.

### [DES-EXT] Extension toolchain and browser targets

The extension moves from plain modules to TypeScript built with WXT. It stays free of an interface framework: the popup is one HTML file and one script.

| Source | Role |
| --- | --- |
| `entrypoints/background.ts` | Request routing, pairing state and native messaging. |
| `entrypoints/popup/` | The toolbar popup. |
| `lib/form.ts` | The page function that finds and fills one login form, injected on demand. |
| `lib/native.ts`, `lib/protocol.ts` | Typed envelopes shared with the fixtures of [DES-WIRE]. |

WXT produces one build per target from this tree. The Chromium build keeps the pinned key and identifier from Open Question 6. The Firefox build is requested as Manifest V3, since the tool's default for Firefox is Manifest V2. It has an event-page background, declares a fixed Gecko identifier and a data-collection declaration, omits the manifest key and sets its minimum version to 153, the first with the document targeting that [DES-BROWSER] uses. Browser differences are isolated in one module: the background context type and the storage area for the pair credential. A target that cannot meet a [DES-BROWSER] guarantee refuses the fill; it does not weaken the check.

One guarantee is weaker on Firefox. Chromium can limit extension storage to trusted contexts; Firefox cannot. The extension registers no content script, so the exposure is to its own injected function. Task 6.6 decides whether the Firefox pair credential moves to session storage, which costs a new pairing after each browser restart, and records the choice.

The desktop's registration from [DES-RELEASE] writes one manifest per browser folder: Chrome, Chromium, Edge and Firefox. Brave is reported to read Chrome's folder. The Firefox manifest names the extension by identifier where the Chromium manifests name an origin. The native host's caller check handles both argument forms: Chromium passes the origin first, and Firefox passes the manifest path first and the identifier second.

[NFR-5] is enforced in the check script: install from the lockfile with scripts disabled, run the preparation step, build twice and compare, and fail on any remote URL or development client in the output. The cross-machine comparison runs in CI. The unit tests run against the built output for each target. The Playwright smoke test covers the Chromium build only, because Playwright cannot load a Firefox extension. The Firefox build has its own harness that drives a real Firefox.

### [DES-UX] Interface principles for every surface

Revision 1.7 follows the maintainer's second hands-on run. The mechanics worked. The surfaces did not guide: text sat in flat lists, the guide showed states that were wrong, and the terminal printed data, errors and hints as one block. The principle below applies to the desktop, the CLI and the extension.

**Plain, structured and guiding.** No custom visual design. Each surface uses the standard controls of its platform, groups related facts, labels every fact, and always shows the next step.

| Rule | Desktop | CLI | Extension |
| --- | --- | --- | --- |
| One primary action per state | One filled button per area. Other actions are outlined. Destructive actions sit apart and confirm. | The last line of every non-ready result is `Next:` with one command or one desktop action. | One filled button per popup state. |
| Facts are labelled and aligned | Label and value pairs in a description list. Repeated items in a table. | Sections with a blank line between them and aligned `label  value` columns. | Label and value rows. |
| State is visible without colour | A tag with a word, and a mark on the selected item. | A word for each state. Colour only on a terminal, and never when `NO_COLOR` is set. | A word for each state. |
| Hints at the point of need | One muted line under a heading, an explanation beside a disabled control, and an empty state that says what to do. | A `Hint:` line only when a state has a known cause. `--help` on every command with one example. | One muted line under the primary action. |
| Same words everywhere | The terms table in the Spec is the vocabulary: project, environment, alias, client, request, grant. | Same. | Same. |
| Nothing secret is shown or copied | Entry titles and field names only. | Names and states only. | Origins and entry titles only. |

Desktop components come from the interface library already in the dependency tree. It follows the shadcn/ui design conventions and offers far more than the first build used, which drew on buttons, inputs, menus, tags and switches only. Phase 7 uses it as follows. Task 7.3 confirms each component at the pinned version; a missing one is replaced by the nearest existing one, never by a new dependency.

| Need | Component |
| --- | --- |
| Where am I | Breadcrumb for **Local access › Projects › shop-api**. Tabs with a count badge for the four lists. |
| Status and counts | A status header built from a group box, a tag for the state and badges for counts. |
| Lists of projects, aliases, clients, browsers and activity | Table with a single action column. Pagination or a virtual list for activity. |
| Facts on a request card | Description list. An alert for the warning line. A progress bar for the remaining time. |
| First-run setup | Stepper with two tracks. |
| Choosing an entry and a field | Searchable list for entries, radio group for fields and use. |
| Choosing an environment or a grant lifetime | Select, or a menu on a split button. |
| Confirming a removal | Dialog that names the target. A sheet for the project detail on narrow windows. |
| Feedback after an action | Notification. A spinner or skeleton while the desktop waits for a terminal or reads a template. |
| Hints | Tooltip for a control, hover card for a term, alert for a blocking condition, the empty-state block for an empty list. |
| Less-used content | Collapsible for literal keys and browsers that are not installed. Accordion for activity detail. |
| Keys and commands | Keyboard-key labels for shortcuts, the clipboard button for copy actions. |
| Structure | Separators, labels and the form layout for every panel with inputs. |

Long paths are shown as the folder name with the home-relative path beneath it. The full path is in a tooltip and in the approval card, where it is security-relevant and shown whole.

### [DES-SCREENS] Desktop screens

These sketches fix structure, grouping and labels. Spacing, colour and exact control sizes follow the interface library's defaults.

**Home.** The setup guide is gone once both tracks are complete. Requests and grants sit above the tabs on every tab.

```text
┌─ Local access ───────────────────────────────────────── [ Back to vault ] ─┐
│                                                                            │
│  ● On for "Personal.kdbx"          3 projects · 2 clients     [ Turn off ] │
│    Suspends after 5 min without input in this window.          [ Pause ]   │
│                                                                            │
│  ┌─ Waiting for you (1) ────────────────────────────────────────────────┐  │
│  │  Run a command · shop-api · staging                       0:51 left  │  │
│  │  /usr/bin/npm test                              [ Review request ]   │  │
│  └──────────────────────────────────────────────────────────────────────┘  │
│                                                                            │
│  ┌─ Active grants (1) ──────────────────────────────────────────────────┐  │
│  │  shop-api · default · /usr/bin/cargo test    until 14:32 · 7 uses    │
│  Keeps working after lock                                            │  │
│  │                                                           [ Stop ]   │  │
│  └──────────────────────────────────────────────────────────────────────┘  │
│                                                                            │
│  [ Projects 3 ]  [ Clients 2 ]  [ Browsers ]  [ Activity ]                 │
│  ──────────────────────────────────────────────────────────────────────    │
│  Project        Environment   Aliases      State           Last used       │
│  shop-api       default       3 of 3       Ready           2 min ago       │
│  shop-api       staging       2 of 3       1 not bound     —               │
│  billing-jobs   default       5 of 5       Ready           yesterday       │
│                                                                            │
│  [ + Add project folder ]        Hint: or run `oxidevault-cli setup` in    │
│                                  the folder.                    [ Copy ]   │
└────────────────────────────────────────────────────────────────────────────┘
```

**First run.** A stepper with two tracks. A step shows **Done** only from recorded state, and a track that the person has not started never shows **To do** for the other track's steps.

```text
┌─ Set up local access ──────────────────────────────────────────────────────┐
│  1 Turn on ── 2 Connect ── 3 Bind ── 4 Try it                              │
│  ✓ Done        ● Now        ○            ○                                 │
│                                                                            │
│  What do you want to connect?                                              │
│  ( • ) A terminal or coding tool      (   ) A browser                      │
│                                                                            │
│  In the project folder, run:                                               │
│  ┌──────────────────────────────────────────────────────────┐              │
│  │ oxidevault-cli setup                                     │  [ Copy ]    │
│  └──────────────────────────────────────────────────────────┘              │
│  It pairs this terminal and shows the project here. Nothing is read        │
│  from the folder until you choose Add.                                     │
│                                                                            │
│  Waiting for a terminal…  1:58 left                   [ Cancel pairing ]   │
└────────────────────────────────────────────────────────────────────────────┘
```

**Project.** One table. The selected row carries a mark as well as a highlight. Unbind and Remove project confirm and name their target.

```text
┌─ Projects › shop-api ──────────────────────────────── [ Remove project… ] ─┐
│  Folder        ~/Workspace/shop-api                                        │
│  Environment   [ default ▾ ]   staging   + Add environment                 │
│  Template      .env.oxidevault · read 2 min ago · 3 aliases, 1 literal     │
│                                                                            │
│  Alias         Key           Receives                        State         │
│  ───────────────────────────────────────────────────────────────────────   │
│  db_user       DB_USER       UserName of "Shop database"     Ready     ⋯   │
│  db_password   DB_PASSWORD   Password of "Shop database"     Ready     ⋯   │
│  mail_token    MAIL_TOKEN    —                               Not bound     │
│                                                              [ Bind ]      │
│                                                                            │
│  2 of 3 ready. Bind mail_token to finish.                                  │
│  When ready:  oxidevault-cli run -- <command>                   [ Copy ]   │
└────────────────────────────────────────────────────────────────────────────┘
```

**Bind an alias.** Three labelled steps in one panel. Fields list names only. The purpose keeps its default.

```text
┌─ Bind mail_token · shop-api · default ─────────────────────────────────────┐
│  1 Entry                                                                   │
│  [ Search entries…                    ]                                    │
│    Mail account                    ✓                                       │
│    Mail relay (staging)                                                    │
│    Suggested: "Mail account" is bound to mail_token in billing-jobs.       │
│                                                                            │
│  2 Field                                                                   │
│  (   ) UserName    ( • ) Password    (   ) api token   (   ) URL           │
│                                                                            │
│  3 Use                                                                     │
│  ( • ) Run command      (   ) Read workflow status                         │
│                                                                            │
│  MAIL_TOKEN will receive Password of "Mail account".                       │
│                                      [ Cancel ]    [ Save binding ]        │
└────────────────────────────────────────────────────────────────────────────┘
```

**Run request.** A description list, then a table of what is released. The whole project path, program path and arguments are shown and are never shortened. **Allow for…** opens a menu of five lifetimes. **Custom…** asks for a number and a unit, minutes or hours, and accepts 5 minutes to 12 hours.

```text
┌─ Run a command? ──────────────────────────────────────────── 0:51 left ────┐
│  Program       /usr/bin/npm                                                │
│  Arguments     test                                                        │
│  Project       /Users/dev/Workspace/shop-api                               │
│  Environment   staging   (.env.oxidevault.staging)                         │
│  Requested by  Terminal "editor" · paired 9 Dec                            │
│                                                                            │
│  Key           Receives                                                    │
│  ─────────────────────────────────────────────────────────                 │
│  DB_USER       UserName of "Shop database"                                 │
│  DB_PASSWORD   Password of "Shop database"                                 │
│  + 1 literal key                                              [ Show ]     │
│                                                                            │
│  ⚠ The program can read and print these values.                            │
│                                                                            │
│  [ Deny ]                  [ Allow for…  ▾ ]          [ Allow once ]       │
│                            ┌──────────────────┐                            │
│                            │ 15 minutes       │                            │
│                            │ 30 minutes       │                            │
│                            │ 1 hour           │                            │
│                            │ 4 hours          │                            │
│                            │ Custom…          │                            │
│                            └──────────────────┘                            │
│  [ ] Keep working after the vault locks                                    │
│      Only DB_USER and DB_PASSWORD stay available, for this command only.   │
│  A timed approval covers this exact program, arguments, project and        │
│  environment only. Without the box it ends when the vault locks; your      │
│  idle lock is 5 minutes.                                                   │
└────────────────────────────────────────────────────────────────────────────┘
```

**Fill request.** The entry choice is a list with a mark, not a full-width button. **Allow once** is unavailable until an entry is chosen, and says why.

```text
┌─ Fill a login? ───────────────────────────────────────────── 0:42 left ────┐
│  Page          https://127.0.0.1:8443                                      │
│  Sends to      https://127.0.0.1:8443/session                              │
│  Fields        User name and password                                      │
│  Requested by  Browser "Chrome" · paired today                             │
│                                                                            │
│  Choose the login to fill                                                  │
│    ( • ) Shop admin          dev@example.test                              │
│    (   ) Shop read-only      viewer@example.test                           │
│                                                                            │
│  The page receives the user name and password. The form is not submitted.  │
│                                                                            │
│  [ Deny ]                                             [ Allow once ]       │
└────────────────────────────────────────────────────────────────────────────┘
```

**Clients and browsers.** Each is a table with one action column. A browser that is not installed is listed under a collapsed "Not installed" group, so the list shows what can be acted on.

```text
  Client              Kind       Paired        Last request     
  ─────────────────────────────────────────────────────────────────────
  editor              Terminal   9 Dec         2 min ago        [ Revoke… ]
  agent-shop-api      Terminal   today         just now         [ Revoke… ]
  Chrome              Browser    today         1 hour ago       [ Revoke… ]

  [ Pair terminal ]  [ Pair browser ]     Hint: give each coding session its
                                          own client so requests do not queue.
```

### [DES-OUTPUT] CLI output

Standard output carries the result. Standard error carries the waiting line, errors, `Next:` and `Hint:`. With `--json`, standard output is one JSON document and nothing else, and the error and next step are fields in it.

```text
$ oxidevault-cli status

  Desktop        reachable
  Local access   on
  Vault          unlocked
  This terminal  paired as "editor"

  Project        ~/Workspace/shop-api
  Environment    default  (.env.oxidevault)

  Alias          Key            State
  db_user        DB_USER        ready
  db_password    DB_PASSWORD    ready
  mail_token     MAIL_TOKEN     not bound

  2 of 3 ready.
  Next: bind mail_token in OxideVault › Local access › Projects › shop-api
```

```text
$ oxidevault-cli status

  Desktop        not reachable
  Local access   unknown
  This terminal  unknown

  Project        ~/Workspace/shop-api
  Environment    default  (.env.oxidevault)
  Aliases        3 declared, not checked

  Next: open OxideVault and turn on local access for the vault.
  Hint: inside a coding tool's sandbox, allow this socket path in the tool's
        settings:  ~/.oxidevault/ipc/broker.sock
```

`--json` prints indented JSON when standard output is a terminal and one line when it is piped. Both forms parse to the same document.

```text
$ oxidevault-cli status --json
{
  "desktop": "unreachable",
  "access": "unknown",
  "pair": "unknown",
  "project": "/Users/dev/Workspace/shop-api",
  "environment": null,
  "aliases": [
    { "name": "db_user", "key": "DB_USER", "state": "unchecked" }
  ],
  "ready": false,
  "error": "desktop_unavailable",
  "next_step": "Open OxideVault and turn on local access for the vault."
}
```

`status --all` reports every environment the folder declares. `projects` lists every project and environment bound in the open vault. Both show names and states and never a value.

```text
$ oxidevault-cli status --all

  Project        ~/Workspace/shop-api

  Environment    Alias          Key            State
  default        db_user        DB_USER        ready
  default        db_password    DB_PASSWORD    ready
  default        mail_token     MAIL_TOKEN     not bound
  staging        db_user        DB_USER        ready
  staging        db_password    DB_PASSWORD    ready
  staging        mail_token     MAIL_TOKEN     ready

  5 of 6 ready.
```

```text
$ oxidevault-cli projects

  Project                    Environment   Aliases    State
  ~/Workspace/shop-api       default       2 of 3     1 not bound
  ~/Workspace/shop-api       staging       3 of 3     ready
  ~/Workspace/billing-jobs   default       5 of 5     ready
```

```text
$ oxidevault-cli run -- npm test
  Waiting for approval in OxideVault…  (shop-api · default · 60 s)
  Approved. Running /usr/bin/npm test
```

```text
$ oxidevault-cli run -- npm test
  Covered by a grant until 14:32 (use 8 of 100). Running /usr/bin/npm test
```

`projects` needs a terminal pair and returns project paths, environment names, alias names and states. It releases nothing and needs no approval. A request that would list a project of another vault is not possible, because the answer covers the open vault only.

### [DES-POPUP] Extension popup

The popup has one state at a time. Each state has a heading, one line of explanation, one primary action and at most one secondary action. The header carries the OxideVault logo and name, and the toolbar icon is the same mark at 16, 32, 48 and 128 pixels, generated from the desktop's icon source.

The popup uses standard components in the shadcn/ui style, the same design basis as the desktop's interface library, so both surfaces look related. The shadcn/ui library itself needs React and a utility-class framework, which [FR-12] and [NFR-5] rule out for code that handles credentials. The extension therefore ships one small hand-written stylesheet and no component dependency:

| Component | Use |
| --- | --- |
| Card with header, content and footer | The popup frame for every state. |
| Button: primary, outline, destructive, ghost | One primary per state. Outline for the secondary action. |
| Badge | The state word: Ready, Not paired, Waiting. |
| Alert | A blocking condition, such as a page that is not HTTPS. |
| Label and value rows, separator | Page origin and fields. |
| Code block | The pairing code, in large spaced digits. |
| Progress | The remaining approval time. |

Colours, radius, spacing and type are CSS variables that mirror the desktop theme, including its accent, and follow the browser's light or dark setting. Focus rings are visible on every control.

```text
┌─ ◆ OxideVault ───────────────┐   ┌─ ◆ OxideVault ───────────────┐
│ Not connected                │   │ Not paired                   │
│ OxideVault is not running,   │   │ This browser is not paired   │
│ or local access is off.      │   │ with OxideVault yet.         │
│                              │   │                              │
│ [ Try again ]                │   │ [ Pair with desktop ]        │
│ Hint: open OxideVault ›      │   │ Hint: choose Pair browser in │
│ Vault › Local access.        │   │ OxideVault first.            │
└──────────────────────────────┘   └──────────────────────────────┘

┌─ OxideVault ─────────────────┐   ┌─ OxideVault ─────────────────┐
│ Compare the code             │   │ Ready · 127.0.0.1:8443       │
│        4 8 2 · 9 1 7         │   │ A login form is on this page.│
│ Is it the same in OxideVault?│   │                              │
│                              │   │ [ Fill this login ]          │
│ [ Codes match ]  [ Cancel ]  │   │ You choose the login and     │
│                              │   │ approve in OxideVault.       │
└──────────────────────────────┘   └──────────────────────────────┘

┌─ OxideVault ─────────────────┐   ┌─ OxideVault ─────────────────┐
│ Waiting for approval         │   │ Filled                       │
│ Choose the login in          │   │ User name and password were  │
│ OxideVault.        0:42 left │   │ filled. Nothing was sent.    │
│                              │   │                              │
│ [ Cancel ]                   │   │ [ Close ]                    │
│ Keep this page visible. You  │   │                              │
│ can switch to OxideVault.    │   │                              │
└──────────────────────────────┘   └──────────────────────────────┘
```

The remaining states follow the same shape: **No login form on this page**, **This page is not HTTPS**, **Denied**, **Expired**, **The page changed, so nothing was filled**, and **Desktop locked**. Each names its next step. The popup never shows a user name, a password or an entry it was not told about by an approved answer.

### [DES-GRANT] Approval for a limited time

A coding tool can issue the same command many times a minute, and several sessions can run at once. A click for each run makes the feature unusable, and a broad grant removes the reason for approval. A grant here is the narrowest thing that removes the repetition.

**What a grant covers.** Exactly the plan the person approved: the pair, the project folder, the environment, the template digest, the resolved program with its recorded identity, the argument list in order, and the set of bindings. A request matches only if every part is equal. A different argument, a changed template or a replaced program asks again.

**What it never covers.** Pairing, adding a project, a browser fill and a workflow-status lookup always ask. A longer lifetime never widens what a grant matches.

| Limit | Value |
| --- | --- |
| Lifetime | Chosen at approval from 15 minutes, 30 minutes, 1 hour, 4 hours or a custom time of 5 minutes to 12 hours. Counted from approval and not extended by use. The card and the grants list show the end as a clock time. |
| Uses | 100 for each 15 minutes of lifetime, so 100 to 4,800. |
| Active grants | 8 for the vault. A ninth offer shows **Allow once** only, with the reason. |
| Storage | Memory of the desktop process only. Never written to the journal or any file. |

A grant ends at the first of: its lifetime, its use count, **Stop** on its row, lock and idle suspension unless it is marked to keep working, **Pause**, **Turn off**, vault switch, quit, revocation of its pair, removal of its project, and any change to a binding or template it covers. Ending is immediate and is recorded.

Each use still runs the full release path from [DES-RUN]: the intent is journalled before release, the plan is rechecked, and the per-pair single pending slot applies. The only step skipped is the prompt. Each use writes a history record that names the grant, so the activity list shows every release.

The offer follows the prompt rules: **Allow for…** is never the default button, is unavailable for the same 500 ms as **Allow once**, and carries its explanation on the card. No lifetime is preselected, so a timed approval always takes two deliberate actions. The last lifetime used is not remembered.

**Continuing while the vault is locked.** Long unattended work is the case this serves: a person approves a command, locks the screen and leaves for hours. Holding the whole vault unlocked for that time would expose every entry. The design instead follows the long-standing key-agent pattern: the vault locks as usual and a narrow, expiring holder keeps serving one thing.

- **Opt-in per grant.** The card has a box, **Keep working after the vault locks**, unticked by default. It names the keys that stay available. Without it, a grant ends at lock, and the card says so when the chosen lifetime is longer than the idle lock.
- **What is held.** At approval the desktop copies the values of that grant's bindings, and nothing else, into a holder that is separate from the vault session. The holder uses the same wiping secret container as the vault's own values and is never written to disk.
- **The vault still locks.** The idle lock, a manual lock and the screen lock behave exactly as before. At lock the vault's keys and every value outside the holders are wiped. No setting lets a grant defer or prevent a lock.
- **What is served while locked.** The endpoint stays open only if a holder exists. A request that matches a held grant runs the release path from [DES-RUN] against the holder. Every other request, including one from the same client, is answered `locked`. Pairing, binding, adding a project and a browser fill are unavailable until the vault is unlocked.
- **What ends it while locked.** Its lifetime, its use limit, **Stop**, quit, logout, a change to the template or the program it covers, and a failed history write. Time asleep counts toward the lifetime. A held value is not refreshed: an entry cannot change while the vault is locked.
- **Control without unlocking.** The lock screen shows the number of grants that are still working and offers **Stop all**. Stopping reduces access, so it needs no password.
- **Report on return.** At the next unlock the desktop shows what ran under each held grant: the command, the count and the times.

The exposure is stated on the card and in the threat model: for the grant's lifetime those values sit in the desktop's memory with nobody watching, and a coding tool that has been misled can run the approved command again. It cannot change the command, the arguments, the project or the keys, and it cannot reach any other entry.

Failure handling: if the desktop cannot write the history record for a use, the use is refused and the grant ends. A grant is never restored after a restart, because nothing was stored.

### [DES-MULTI] One vault, many projects

The maintainer's working case is about five project folders against one vault, each with its own coding session. Bindings are already scoped by folder and environment. The gaps are concurrency, overview and setup cost.

- **Add from the desktop.** **Add project folder** opens a folder picker, shows the path and reads the template after confirmation, the same rule as `show_project`. Several folders can be added one after another without leaving the screen.
- **A client per session.** Each terminal session can pair under its own label, kept in a per-session token file named by `OXIDEVAULT_CLIENT`. One pending request per client then means sessions do not queue behind each other. The eight desktop slots and the FIFO still bound the total.
- **Requests grouped by project.** The waiting area and the Dock badge count are per request; each card leads with the project name and environment.
- **Reuse as a suggestion.** When an alias name is already bound in another project of the vault, the picker offers that entry and field as a suggestion. Nothing is bound until the person saves.
- **Per-project control.** A project row offers **Pause project**, which refuses its requests with `suspended` and ends its grants, and the activity list filters by project.
- **Where an entry is used.** The entry's detail view in the vault lists the projects and aliases bound to it, with a link to each project. Deleting or moving an entry that has bindings says so first.

A binding never applies outside its folder and environment. A suggestion carries an entry title and field name that the person can already see in the open vault.

### [DES-DEC] Key Decisions

| Decision | Reason |
| --- | --- |
| Separate CLI executable and headless parser | Preserves desktop launch behavior and lets CI validate a project without an unlocked vault. |
| Explicit environment release, API operation and browser fill | Each has a distinct recipient, approval prompt and permission. |
| Local approval with a narrow provider adapter | Supports a real build-status lookup without opening an inbound network service or exposing the token to the coding tool. |
| Qualify each installed host separately | A successful Rust build does not exercise browser registration, discovery or removal. |
| Single-use approval with no timed or reusable grant | A pair label is self-declared and a same-user process can imitate a client, so each operation needs its own decision. |
| Policy, pairs and history stored outside the KDBX | A copied vault grants nothing on another machine and stays a standard KDBX file for other clients. |
| The CLI starts the `run` child (proposed, pending task 0.3) | A CLI-started child retains the terminal, signals and exit behavior while the CLI supplies a minimal environment. The cost: the CLI holds the values briefly, and the desktop cannot enforce which program a modified client starts. The rejected alternative, a desktop-started child over pipes, enforces the executable but breaks interactive tools and most toolchains. |
| No output scrubbing | Comparable tools document their scrubbing as incomplete. An honest prompt is preferred to a partial control. |
| Contract first, then parallel lanes | Frozen fixtures and a scripted broker let the CLI, provider and browser lanes proceed without the desktop. |
| Setup starts from the project, not the entry | The first hands-on run showed that an entry-first form hides the binding step and takes one pass per value. |
| A terminal may ask the desktop to show a project, and nothing more | The request carries a path and releases nothing. The user confirms a new folder before its template is read. |
| Copy actions for commands only | Local access exists to keep values off the clipboard, and the pairing code is a check to be read, not pasted. |
| The environment is part of a binding's scope | A dev approval must not release a production value, and one alias name should serve every environment. |
| WXT with plain TypeScript for the extension | The maintainer chose WXT to reach every major browser from one source tree. Leaving out an interface framework keeps the dependency set small for code that handles credentials. |
| Standard components and structure, no custom visual design | The maintainer asked for good use of controls, groupings and labels, not decoration. It also adds no interface dependency to a credential path. |
| A grant covers one exact plan | A coding tool repeats the same command. An exact match removes the repetition and keeps each approval about one thing the person read. |
| Five lifetimes with a custom one, capped at 12 hours | The maintainer asked for standard minute and hour choices plus a custom one, and described unattended work of about ten hours. Twelve hours covers it and matches the hard limit comparable tools use. No lifetime changes what a grant matches. |
| A grant may outlast the vault lock; the lock is never deferred | Unattended work needs access after the person leaves. Holding only the grant's own values keeps every other entry locked, which holding the vault unlocked would not. |
| shadcn/ui conventions in the extension, without the library | The desktop's interface library already follows them, so the surfaces match. The library itself needs an interface framework that the supply-chain rule excludes. |
| Grants live in memory only | A grant that is never written cannot be restored, replayed or edited by another process, and ends with the session. |
| A client per coding session | One pending request per client then gives concurrency across sessions without widening what one client can queue. |
| `--json` output is one document on standard output | A coding tool or script parses it. Text after the document broke parsing in the second hands-on run. |

### [DES-QUESTIONS] Open Technical Questions

| # | Question | Status | Resolved by |
| --- | --- | --- | --- |
| 1 | Which crate provides the socket, named pipe and peer checks without `unsafe` in the workspace, and on which OSes is it proven? | Open | 0.1 |
| 2 | Does a CLI-started child receive only its platform baseline and approved assignments while preserving terminal, signals and exit behavior on each OS, including Windows where the CLI cannot replace itself? | Open | 0.3 |
| 3 | SQLite or an append-only file for policy and history, and which HTTP client for the provider adapter? | Resolved: an append-only journal, and `ureq` with `rustls` | 0.2 |
| 4 | Can the extension action be triggered by automation, or does the browser gate need an attended run? | Open | 0.4 |
| 5 | Can a GPUI foreground handler receive requests without holding a `Session` entity across a wait? | Open | 0.3 |
| 6 | Which Firefox manifest version does WXT emit, and does Firefox support the document targeting that [DES-BROWSER] relies on? | Answered by research, to be confirmed: Manifest V2 unless Manifest V3 is requested, and targeting from Firefox 153 | 6.6 |
| 7 | Can a GPUI application raise a system notification on macOS from an unsigned development build? | Open | 6.4 |
| 8 | Which interface library components exist at the pinned version for the stepper, description list, table and searchable list, and what replaces a missing one? | Open | 7.3 |
| 9 | Can the broker compare a monotonic deadline across system sleep, so that a grant cannot outlive its lifetime in wall time? | Open | 7.2 |

<!-- SPRINT-SECTION-END: DESIGN -->

<!-- SPRINT-SECTION-START: TASKS -->

## 3. Tasks

### Task Numbering Convention

- **0.x** — Evidence probes and decisions. No product code merges.
- **1.x** — Contract freeze. One owner, serial.
- **2.x** — Foundations. Five independent lanes.
- **3.x** — Desktop broker.
- **4.x** — Client workflows. Four independent lanes.
- **5.x** — Packaging and qualification.
- **6.x** — Workflow revision after the first hands-on run.

References use Node IDs: `[FR-X]`, `[NFR-X]` (Spec section), `[DES-X]` (Design section), `[X.Y]` (this Tasks section).

### Execution rules for parallel work

A coordinator assigns each task group to one implementer and integrates the results. An implementer can be a subagent.

1. **One task group, one implementer, one change.** Use one linked application checkout for the sprint. Parallel owners edit disjoint files there. The coordinator integrates each wave; create another checkout only if isolation is needed. Commits and pushes follow the maintainer's standing approval rule.
2. **Exclusive files within a wave.** The `files` comment lists what a task may create or edit. Two tasks in the same wave never share a file. A later wave may edit a file that an earlier, completed task owned.
3. **Shared files have one owner.** Task 1.1 owns the workspace `Cargo.toml`, `Cargo.lock`, every crate manifest and all module declarations. After gate G1, a lane that needs a manifest or lock change stops and asks the coordinator.
4. **The contract is frozen at G1.** Protocol types, error codes, exit statuses and fixtures change only through the coordinator, with a version bump and a journal entry.
5. **Stop and report.** An implementer stops, without working around the obstacle, when a task requires a new dependency, a file outside its list, a change to a frozen fixture, a weaker criterion, or a decision listed under Open Questions.
6. **Mode.** `agent` criteria are deterministic and run without a person. `attended` criteria need a person at a GUI or a live credential. Only the maintainer marks an attended criterion complete.
7. **Evidence.** Each criterion names a command or an observation. Use synthetic data. A criterion passes on observed behaviour. Compilation, a skipped test or an ignored test does not count.

### Waves and gates

| Wave | Runs in parallel | Leaves the wave when |
| --- | --- | --- |
| 0 | 0.1, 0.2, 0.3, 0.4, 0.5 | **G0**: record probe results, provisional scope and dependency decisions. Reserve final browser inclusion for G3. |
| 1 | 1.1, then 1.2 | **G1**: the layering check passes and the fixtures are frozen. |
| 2 | 2.1, 2.2, 2.3, 2.4, 2.5 | **G2**: every lane's tests pass together on the integration branch. |
| 3 | 3.1 and 3.2, then 3.3 | **G3**: the 3.3 protocol test client receives `check_bindings` answers over real OS IPC from the desktop and the lifecycle suite passes. Task 4.1 then proves the production CLI route. The browser decision is recorded. |
| 4 | 4.1, 4.2, 4.3, 4.4. Development may start at G2 against the scripted broker. Real-desktop criteria need G3. | **G4**: every retained workflow passes its E2E gate. Use a witnessed browser gesture if automation is unavailable. If G3 defers the browser, transfer its acceptance criteria, extension packaging and installed-browser checks together and record them as deferred. |
| 5 | 5.1, then 5.2, then 5.3 | Evidence for every Acceptance Criterion is in the journal. |
| 6 | 6.1, then 6.2, 6.5 and 6.6 in parallel, then 6.3, then 6.4, then 6.7 | **G6**: the maintainer completes the walkthrough in 6.7 without help and the automated qualification passes again. |
| 7 | 7.1, then 7.2, 7.5 and 7.6 in parallel, then 7.3, then 7.4 and 7.7, then 7.8 | **G7**: the maintainer completes the attended criteria in 7.8 and the automated qualification passes on the same build. |

```text
0.1 ─┐
0.2 ─┤
0.3 ─┼─ G0 ─ 1.1 ─ 1.2 ─ G1 ─┬─ 2.1 ─────────────────────┬─ 4.1 ─┐
0.4 ─┤                       ├─ 2.2 ─┬─ 3.1 ─┐           ├─ 4.2 ─┤
0.5 ─┘                       ├─ 2.3 ─┼─ 3.2 ─┼─ 3.3 ─ G3 ┼─ 4.3 ─┼─ G4 ─ 5.1 ─ 5.2 ─ 5.3
                             ├─ 2.4 ─┤       │           └─ 4.4 ─┘
                             └─ 2.5 ─┴───────┘
```

### Phase 0: Evidence probes and decisions

> Ref: [DES-DEC], [DES-QUESTIONS]. Probes live on throwaway branches. Record results in the sprint journal. Nothing from this phase merges.

#### 0.1 Probe local transport and peer identity

<!-- files: throwaway branch only; results in the sprint journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [NFR-4] [DES-WIRE] [DES-QUESTIONS] -->

**Mode:** agent on macOS and Linux, attended on Windows. **Depends on:** baseline only. **Answers:** Open Questions 2 and 7.

- [ ] A two-process probe builds under `unsafe_code = "forbid"` and shows a server and a client each verifying the other's OS user on a Unix socket (macOS, Linux) and a named pipe (Windows). A peer under a second OS user is refused.
- [ ] A second listener cannot unlink or replace a live endpoint. A Windows remote client is rejected.
- [ ] The probe client runs from the sandboxed shell of each target coding tool. The journal records reachable or blocked per tool and OS.
- [ ] The journal names the selected crate, version, features and licence, and marks each OS as proven, failed or untested.

#### 0.2 Probe the store and review new dependencies

<!-- files: throwaway branch only; results in the sprint journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-7] [NFR-2] [DES-WIRE] [DES-GITHUB] [DES-DEC] -->

**Mode:** agent. **Depends on:** baseline only. **Answers:** Open Question 4.

- [ ] Kill the probe process between intent commit and outcome on each OS. On restart the intent is present and classified `unknown`. Kill it before the commit and no intent exists.
- [ ] Compare SQLite with an append-only file on build time, binary size, licence, file permissions of sidecar files and behaviour on a full disk.
- [ ] Propose one HTTP client for the provider adapter with TLS verification on, redirects off and no ambient credentials. List its transitive dependencies and licences.
- [ ] The journal holds one recommendation per dependency for maintainer approval.

#### 0.3 Probe foreground handoff and the launch model

<!-- files: throwaway branch only; results in the sprint journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-4] [DES-SESSION] [DES-RUN] [DES-QUESTIONS] -->

**Mode:** agent, with one attended macOS observation. **Depends on:** baseline only. **Answers:** Open Question 1.

- [ ] A background listener hands a message to a GPUI foreground handler through a bounded channel without holding a `Session` entity across a wait. A full channel rejects the next message.
- [ ] A child started by the probe CLI runs `cargo`, `python3`, `node` and one interactive terminal program on each OS. It receives the platform baseline and approved assignments, handles Ctrl-C, and returns its own exit status to the calling shell.
- [ ] On Windows, where the CLI cannot replace itself, record console, Ctrl-C and exit-status behaviour. On Unix, confirm the CLI process no longer exists after the child starts.
- [ ] The journal states whether the CLI-start model stands or the Design returns to Draft.

#### 0.4 Probe Chromium native messaging and automation

<!-- files: throwaway branch only; results in the sprint journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-6] [DES-BROWSER] [DES-RELEASE] [DES-QUESTIONS] -->

**Mode:** agent, with attended fallback. **Depends on:** baseline only. **Answers:** Open Questions 3 and 6.

- [ ] An unpacked MV3 extension with a pinned key keeps one extension ID across profiles and reaches a stub native host through a per-user registration on each OS.
- [ ] `scripting.executeScript` returns a `documentId`. A same-origin reload produces a different one and a write targeted at the old one fails.
- [ ] Automation triggers the extension action in a fresh Chromium profile without a person. If it cannot, the journal records the attended procedure that replaces it.

#### 0.5 Draft the threat-model change

<!-- files: sprint planning notes -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [NFR-2] [DES-DEC] -->

**Mode:** agent draft, maintainer review. **Depends on:** baseline only.

- [ ] The draft states what an approval protects, what a same-user process can still do, what a launched child or a filled page retains, and that a pair label is unverified.
- [ ] Each statement cites the requirement or design rule that enforces it, or is marked as an accepted limit.

### Phase 1: Contract freeze

> Ref: [DES-ARCH], [DES-WIRE], [DES-TEMPLATE]. One owner. Starts after G0.

#### 1.1 Scaffold crates, modules and file ownership

<!-- files: Cargo.toml, Cargo.lock, crates/oxidevault-access/**, crates/oxidevault-cli/**, crates/oxidevault-native-host/**, crates/oxidevault-app/Cargo.toml, crates/oxidevault-app/src/lib.rs, crates/oxidevault-app/src/access/mod.rs, extensions/browser/manifest.json -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [NFR-3] [DES-ARCH] -->

**Mode:** agent. **Depends on:** G0.

- [ ] The workspace builds with three new crates and one compiling stub file for every module a later task owns: CLI `check`, `check_online`, `pair`, `run` and `agent`; desktop `access/{ui,policy,store,broker,readiness,launch,github,fill,registration}.rs`.
- [ ] Every dependency approved at G0 is declared and locked here. `cargo tree -p oxidevault-cli` and `cargo tree -p oxidevault-native-host` show neither GPUI nor the vault core. The core builds alone.
- [ ] `oxidevault <fixture-path>` still opens the desktop and `oxidevault-cli --help` lists the five commands. `scripts/check.rs` passes.

#### 1.2 Freeze protocol types, codes and fixtures

<!-- files: crates/oxidevault-access/src/{protocol,codes,testing}.rs, crates/oxidevault-access/tests/fixtures/**, crates/oxidevault-access/tests/protocol.rs, crates/oxidevault-app/src/access/mod.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [DES-WIRE] [DES-TEMPLATE] [DES-SESSION] -->

**Mode:** agent. **Depends on:** 1.1.

- [ ] Typed requests and responses exist for `check_bindings`, `launch`, `workflow_status`, `prepare_fill`, `redeem_fill` and `fill_ack`, plus connection-bound `launch_ack` and optional `launch_failed` observations, with strict decoding. One fixture pair per operation and one per stable error code round-trips in `cargo test --locked -p oxidevault-access --test protocol`.
- [ ] One table maps every error code to a CLI exit status and every request state to its allowed successors. A test rejects an unmapped code.
- [ ] A scripted broker behind a `test-util` feature replays fixtures over an in-memory connection. It ships in no release binary.
- [ ] The desktop `access/mod.rs` declares the prepared-operation types that `launch.rs`, `github.rs` and `fill.rs` accept. The coordinator records the frozen fixture revision in the journal.

### Phase 2: Foundations

> Ref: [DES-TEMPLATE], [DES-WIRE], [DES-SESSION], [DES-ARCH]. Five lanes start at G1 and share no file.

#### 2.1 Parse the template and check it offline

<!-- files: crates/oxidevault-access/src/template.rs, crates/oxidevault-cli/src/check.rs, crates/oxidevault-cli/tests/check.rs, crates/oxidevault-cli/tests/fixtures/** -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-2] [DES-TEMPLATE] -->

**Mode:** agent. **Depends on:** G1.

- [ ] `cargo test --locked -p oxidevault-cli --test check` runs the built binary in a fresh temporary directory with no endpoint present. It asserts exact output and exit status for the example, duplicate keys, mixed-case aliases, missing braces, an embedded reference, an empty literal, a value containing `=`, CRLF, NUL, a 64 KiB + 1 file and 129 assignments.
- [ ] A malformed line reports its line number and key. A test places a marker in the value and asserts the marker is absent from stdout and stderr.

#### 2.2 Build the transport, framing and pairing

<!-- files: crates/oxidevault-access/src/{frame,client,server,pairing,credential}.rs, crates/oxidevault-access/src/transport/**, crates/oxidevault-access/tests/local_transport.rs, crates/oxidevault-cli/src/pair.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [NFR-4] [DES-WIRE] -->

**Mode:** agent. **Depends on:** G1 and the 0.1 decision.

- [ ] `cargo test --locked -p oxidevault-access --test local_transport` runs separate client and listener processes over a real socket or pipe. It rejects unpaired, wrong-role, oversized, zero-length, truncated, unknown-version and replayed frames before any request reaches the handler.
- [ ] Pairing completes only inside an open two-minute window, shows the same comparison code at both ends and stores the bearer in a user-private file. A concurrent request cannot substitute another enrollment connection. A second profile cannot authenticate with its own empty store. An abandoned enrollment closes. A revoked pair is refused after a listener restart.
- [ ] A second listener leaves the first serving its client. The limits of one operation per connection, one pending approval per pair across connections and eight pending per desktop are enforced.
- [ ] A platform without a passing proof from 0.1 compiles with the transport disabled and reports `unavailable`.

#### 2.3 Build the policy and history store

<!-- files: crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/tests/local_access_store.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-7] [NFR-2] [DES-WIRE] -->

**Mode:** agent. **Depends on:** G1 and the 0.2 decision.

- [ ] Pairs, bindings and events persist across reopen in a disposable directory. The binding key is unique on vault, project, alias and purpose. An unknown store version, a corrupt file and a failed atomic update each return a distinct error and leave the previous binding active.
- [ ] An intent commits durably before the store reports ready-to-dispatch. An unmatched intent becomes `unknown` on reopen and never yields a runnable grant. Completed history rotates at 500 records and unresolved intents are retained.
- [ ] The store files and sidecars are readable by the owner only. A test asserts that no column receives a field value, an argument or child output.

#### 2.4 Add the read-only vault projection

<!-- files: crates/oxidevault-core/src/{service,entries}.rs, crates/oxidevault-core/tests/access_projection.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-2] [NFR-3] [DES-ARCH] -->

**Mode:** agent. **Depends on:** G1.

- [ ] The service answers whether an entry and field are eligible without returning the value, returns one eligible field value by entry and field identifier, and returns eligible candidate IDs, titles and URLs. The desktop owns URL normalization and matches scheme, host and effective port. Recycled entries, expired entries, TOTP, attachments and history versions are refused.
- [ ] None of the new calls is a write. A synthetic KDBX hashes identically before and after every call, including on a read-only file.
- [ ] The core gains no dependency and no knowledge of requests, origins or permissions. Test exact HTTPS origin matching and wrong-port exclusion in the desktop layer. `cargo tree -p oxidevault-core` is unchanged apart from the version.

#### 2.5 Implement the grant gate and policy state machine

<!-- files: crates/oxidevault-app/src/access/policy.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [DES-SESSION] [DES-WIRE] -->

**Mode:** agent. **Depends on:** G1.

- [ ] The one-use gate from the design passes its replay, cross-peer, stale-epoch and exact-expiry tests with an injected monotonic clock and no GPUI dependency.
- [ ] Every transition in `received → pending → committed → delivered/failed/unknown` and each pre-dispatch terminal state has a test. Lock, switch, revocation, binding edit, disable and idle suspension each cancel every uncommitted request.
- [ ] Pending prompts form one first-in, first-out queue with one visible prompt. A ninth distinct pair cannot queue at capacity. A second approval request from an already pending pair on a separate connection returns `busy` without another notification.

### Phase 3: Desktop broker

> Ref: [DES-SESSION], [DES-WIRE]. 3.1 and 3.2 run in parallel at G2. 3.3 follows both.

#### 3.1 Wire the broker to the session lifecycle

<!-- files: crates/oxidevault-app/src/{app,session,idle}.rs, crates/oxidevault-app/src/access/{broker,readiness}.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-2] [NFR-1] [NFR-2] [DES-SESSION] [DES-ARCH] -->

**Mode:** agent. **Depends on:** 2.2, 2.4, 2.5.

- [ ] The root view owns the broker for the window lifetime. The listener starts only while local access is enabled for the open vault and stops on disable. Blocking disk, network and pipe I/O stay off the GPUI thread.
- [ ] Each unlock gets a new epoch. `Session::leave`, save, recovery copy and format upgrade invalidate the old epoch before the service is released. A late response from an old epoch reaches no client.
- [ ] A request never focuses the window or touches `Activity`. The idle deadline is checked at intake and at dispatch. After it elapses, access stays suspended until an explicit resume, including with a dirty editor.
- [ ] `check_bindings` answers `ready` or `missing` from the store and the projection without fetching a value.

#### 3.2 Build the local access screens

<!-- files: crates/oxidevault-app/src/access/ui.rs, crates/oxidevault-app/src/{shell,dialogs,actions}.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-7] [NFR-1] [DES-SESSION] -->

**Mode:** agent. **Depends on:** 2.3, 2.5.

- [ ] **Vault → Local access** enables access, opens a pairing window for one role, lists and revokes pairs, creates, edits and revokes bindings with the entry and field picker, and lists recent history.
- [ ] The approval prompt shows **Deny** and **Allow once** with Deny as the default, renders every field from trusted state, escapes arguments and ignores a second click. Escape, window close, disconnect and timeout cancel.
- [ ] An open save, unlock or unsaved-edit dialog stays in front and the request receives `busy`. A moved project, a missing field, a recycled entry and an expired entry each show a distinct, actionable state.

#### 3.3 Verify lifecycle and races through the real controls

<!-- files: crates/oxidevault-app/tests/local_access_ui.rs, crates/oxidevault-app/tests/support/local_access.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-7] [NFR-1] [NFR-2] [DES-SESSION] [DES-WIRE] [DES-RELEASE] -->

**Mode:** agent. **Depends on:** 3.1, 3.2.

- [ ] A protocol client in the harness must obtain real readiness over the OS transport, independently of the later CLI command in 4.1. The shared harness opens a disposable vault, registers an isolated endpoint, spawns the built CLI under a clean environment and drives the same approval controls the application uses. No IPC method can approve a request.
- [ ] `cargo test --locked -p oxidevault-app --test local_access_ui` pairs, binds, quits, reopens and revokes through GPUI. Two simultaneous requests never share a button target.
- [ ] With a controlled clock, test before, at and after the idle deadline without waiting for the background poll, including dirty edits. After resume the original draft saves and reopens.
- [ ] Hold dispatch at a barrier, then lock, switch vault, revoke, edit the binding, start save, recovery or upgrade, or disconnect. Each yields zero downstream side effects. A failed intent write yields zero dispatches. A restart after intent records `unknown` and replays nothing.

### Phase 4: Client workflows

> Ref: [DES-RUN], [DES-GITHUB], [DES-BROWSER]. Four lanes share no file. Each consumes the 3.3 harness without editing it.

#### 4.1 Report binding readiness from the CLI

<!-- files: crates/oxidevault-cli/src/check_online.rs, crates/oxidevault-app/tests/check_e2e.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-2] [FR-3] [DES-TEMPLATE] -->

**Mode:** agent. **Depends on:** 2.1, 2.2; real-desktop criteria need G3.

- [ ] `cargo test --locked -p oxidevault-app --test check_e2e` shows `missing` with status 3, then `ready` with status 0 after binding through the desktop controls.
- [ ] An absent listener yields only `desktop unavailable`. Test a more detailed state only for an authenticated, connected peer. Bind the same alias in two projects and verify each resolves only its own binding; refuse a third unregistered project. `--offline` opens no connection, asserted by an endpoint that fails the test on connect.

#### 4.2 Deliver the terminal run workflow

<!-- files: crates/oxidevault-cli/src/run.rs, crates/oxidevault-app/src/access/launch.rs, crates/oxidevault-app/tests/launch_e2e.rs, crates/oxidevault-app/tests/probes/** -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-4] [FR-7] [NFR-2] [DES-TEMPLATE] [DES-RUN] [DES-SESSION] -->

**Mode:** agent. **Depends on:** 2.1, 2.2, the 0.3 decision; real-desktop criteria need G3.

- [ ] `cargo test --locked -p oxidevault-app --test launch_e2e` drives the built CLI against the desktop broker with synthetic Rust and Python probes. It asserts the value and argv inside the child, a sentinel file on Allow, no sentinel on Deny, a baseline key, an approved assignment overriding an ambient test value, absence of an unrelated ambient credential and runtime startup setting, and the exact exit status.
- [ ] Replace the template, then the executable, between prompt and dispatch. Neither spawns. A repeated approved request ID produces one sentinel. Test exec failure after confirmed receipt, an oversized encoded bundle and disconnect mid-reply. Verify disclosure history separately from process outcome.
- [ ] A loader-redirecting key in the template and a non-Unicode argument each fail before the prompt with a prefixed CLI diagnostic. An interactive probe run under a pseudo-terminal reads a line and exits with its own status.
- [ ] Captured CLI diagnostics, desktop diagnostics and history contain no synthetic marker, argument or child output. The CLI writes no value to disk.

#### 4.3 Deliver the workflow-status lookup

<!-- files: crates/oxidevault-cli/src/agent.rs, crates/oxidevault-app/src/access/github.rs, crates/oxidevault-app/tests/workflow_status.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-5] [FR-7] [NFR-1] [DES-GITHUB] [DES-SESSION] [DES-WIRE] -->

**Mode:** agent. **Depends on:** 2.2, the 0.2 decision; real-desktop criteria need G3.

- [ ] `cargo test --locked -p oxidevault-app --test workflow_status` uses an injected transport that only the test harness can substitute. It counts requests and checks exact paths, the presence of the auth header and the three permitted result fields.
- [ ] Cases: older attempts, a different repository or SHA in a response, the five-page limit returning `incomplete`, a redirect, a timeout, rate limiting, no run, an inaccessible run, a job name containing the credential, and a pinned ID that no longer matches returning `binding_changed`, an empty first lookup leaving IDs unset, and competing first-use writes to the same binding revision.
- [ ] Denial, lock or suspension before dispatch makes zero provider requests. The production adapter exposes no route other than the two GET paths in the design.

#### 4.4 Deliver Chromium pairing and fill

<!-- files: extensions/browser/**, crates/oxidevault-native-host/src/**, crates/oxidevault-native-host/tests/**, crates/oxidevault-app/src/access/fill.rs, crates/oxidevault-app/tests/fill_broker.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-6] [FR-7] [NFR-1] [DES-BROWSER] [DES-WIRE] [DES-SESSION] -->

**Mode:** agent, or attended where 0.4 found the gesture cannot be automated. **Depends on:** 2.2, 2.4, the 0.4 decision and the G3 browser decision.

- [ ] Unit tests cover native-message frame parsing, length validation before allocation and origin matching on scheme, host and effective port. `fill_broker` proves that a terminal pair cannot call a fill operation and a browser pair cannot call `launch` or `workflow_status`.
- [ ] A named browser harness under `extensions/browser/e2e/` records browser build, extension ID and host version. The real extension in an isolated Chromium profile, with a registered native host, a temporary CA for a local HTTPS form and a real desktop session, fills the selected username and password once. The form is not submitted. Logs and extension storage hold no synthetic marker.
- [ ] No fill occurs for a wrong effective port, a same-origin reload, a changed form action, replaced inputs, an iframe, a stale ticket or a revoked pair. A lost acknowledgement after delivery records `unknown`.
- [ ] Browser tracing, video and screenshots are off while synthetic markers are present.

### Phase 5: Packaging and qualification

> Ref: [DES-RELEASE]. Serial. Starts at G4.

#### 5.1 Package the helpers and browser registration

<!-- files: scripts/mac-bundle.rs, scripts/package-desktop.rs, crates/oxidevault-app/packaging/**, crates/oxidevault-app/src/access/{registration,ui}.rs, .github/workflows/platform-builds.yml -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-6] [NFR-4] [DES-RELEASE] [DES-ARCH] -->

**Mode:** agent for build scripts, attended for installed artifacts. **Depends on:** G4.

- [ ] For the retained browser lane, ship a version-matched unpacked extension with its stable manifest key and per-user setup instructions. Test installation from those shipped files. Each package stages the required binaries: the macOS Universal bundle, the Linux `.deb` and portable archive, and the Windows installer and portable archive.
- [ ] Register, repair and remove actions write per-user native-host registration from the current installation path, keep an ownership marker and never remove another installation's registration.
- [ ] Local access is off after a fresh install. A failed host registration leaves the desktop and `check --offline` usable. A platform gated off under [NFR-4] shows the feature as unavailable.

#### 5.2 Run the automated qualification

<!-- files: scripts/check.rs, docs/security/threat-model.md -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-2] [FR-4] [FR-5] [FR-7] [NFR-1] [NFR-2] [NFR-3] [DES-ARCH] [DES-RELEASE] -->

**Mode:** agent. **Depends on:** 5.1.

- [ ] `scripts/check.rs` and every command in the design's integration gate pass from a clean checkout-specific target directory. A fixture setup failure fails its test.
- [ ] A disposable KDBX hashes identically before and after every read-only flow. With local access disabled, the existing open, edit, save, reopen, lock and idle suites pass unchanged.
- [ ] The approved threat-model text from 0.5 is in `docs/security/threat-model.md`. Record the revision that contains the reviewed text.

#### 5.3 Complete the attended qualification and evidence record

<!-- files: sprint verification journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-4] [FR-5] [FR-6] [NFR-4] [DES-RUN] [DES-GITHUB] [DES-BROWSER] [DES-RELEASE] -->

**Mode:** attended. **Depends on:** 5.2.

- [ ] Run the package matrix from the design on each target OS and architecture, including the moved portable directory and the two-installation unregister case.
- [ ] Run the sample project from an editor terminal and from each target coding tool. Record the observed output without credentials and whether the tool's sandbox reached the desktop.
- [ ] Run one live lookup with the dedicated read-only test credential. Select the reference run independently by repository, workflow and SHA and verify the expected attempt with `gh run view <id> --attempt <n>`. Compare the permitted result fields. Keep run ID and attempt in the attended test record only. Record fixture and live outcomes separately.
- [ ] Perform one fill in Google Chrome stable with a real toolbar click.
- [ ] The journal records base revision, OS and architecture, versions, commands, pass, fail or untested, and evidence type: unit, subprocess, GPUI, real browser, installed artifact or live provider.

### Phase 6: Workflow revision

Phase 6 changes code that phases 2 to 5 delivered. The CLI constructs the child environment, the desktop broker owns prompt admission, and the browser harness owns leak detection. These changes add no API or dependency to the vault core. Rule 4 applies: task 6.1 is the coordinator's contract change, with a protocol version bump and a journal entry, and it completes before any other 6.x task starts.

**Start here on macOS arm64.** The coordinator records the application revision and reviews the existing G4 evidence against the retained workflows. List any missing attended observations with their task IDs and the person needed. While these are pending, prepare the 6.1 fixture changes and run the protocol tests locally. Freeze the contract when its G4 prerequisite is evidenced. Give all three parallel owners the same fixture revision.

| After 6.1 | Owner and first test | Handoff evidence |
| --- | --- | --- |
| 6.2 | Desktop broker owner. Run `cargo test --locked -p oxidevault-app --test local_access_ui` with synchronized requests from two connections of one pair. | Admission counts, the losing response, progress for another pair and slot release on each terminal path. |
| 6.5 | CLI owner. Build the three binaries under [DES-RELEASE], then run `cargo test --locked -p oxidevault-app --test launch_e2e` with a synthetic caller environment. | Exact child key set, unchanged parent, terminal I/O, signal and exit results. |
| 6.6 | Extension owner. Use the production bundle, disposable profiles, local HTTPS fixture, installed host and desktop. Run Allow, Deny and navigation cases on each browser. | Record browser version, repeatable harness command, capture coverage and positive-control results per browser. |

Give the coordinator the revision, command, result and outstanding observations for each lane. Task 6.7 integrates this evidence and repeats qualification on one build.

#### 6.1 Amend the contract for projects, environments and history

<!-- files: crates/oxidevault-access/src/{protocol,codes,template,testing}.rs, crates/oxidevault-access/tests/protocol.rs, crates/oxidevault-access/tests/fixtures/** -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-8] [FR-9] [FR-10] [FR-11] [DES-FLOW] [DES-ENV] [DES-WIRE] [DES-RUN] -->

**Mode:** agent. **Depends on:** G4.

- [x] The protocol gains `show_project` and an optional environment on `check_bindings`, `launch` (CLI `run`) and `show_project`. The protocol version is bumped, and an older client receives `unsupported protocol version`.
- [x] The shared template validator rejects every reserved key in [DES-RUN] before prompting or looking up a value, including platform-specific case variants.
- [x] Environment names are validated by one shared function. Fixtures cover a valid name, each kind of invalid name and a name that would escape the folder.
- [x] History kinds for enable, disable, pair, revoke, bind and unbind are defined with their fields. No kind carries a value, an entry title or an argument.
- [x] The scripted broker answers the revised requests. `cargo test --locked -p oxidevault-access --test protocol` passes with the regenerated fixtures, including an older client and the `busy` response. The coordinator records the fixture revision.

#### 6.2 Scope bindings, enforce one pending approval per pair and record administrative actions

<!-- files: crates/oxidevault-app/src/access/{store,policy,launch,broker}.rs, crates/oxidevault-app/tests/local_access_ui.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-10] [FR-11] [NFR-1] [NFR-2] [DES-ENV] [DES-WIRE] [DES-SESSION] -->

**Mode:** agent. **Depends on:** 6.1.

- [x] A binding's identity includes the environment. A journal written before this revision loads with every binding in the default environment, and a test proves it with a stored fixture.
- [x] An approval for one environment is refused for another with `plan changed`.
- [x] Each of enable, disable, pair, revoke, bind and unbind appends a history record in the same journal write as the change it describes.
- [x] A failed write leaves neither the change nor the record, and the store stays fail-closed.
- [x] Race two authenticated connections of one pair. Exactly one approval queues and emits a notification. The other gets `busy` without field access or dispatch. A different pair can queue. Repeat while the first request is queued and while it is visible.
- [x] Test release after approval, denial, timeout, disconnect and session invalidation. A new request can claim the freed slot when authorized. A late cleanup from the previous request cannot clear the new slot.

#### 6.3 Build the project-first screen

<!-- files: crates/oxidevault-app/src/access/{ui,mod}.rs, crates/oxidevault-app/src/{app,shell}.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-8] [FR-11] [DES-FLOW] [DES-SESSION] -->

**Mode:** agent. **Depends on:** 6.2.

- [x] The screen has the six areas of [DES-FLOW]. Pending requests stay visible from every tab.
- [x] Adding a folder lists every alias of its template with key and state. A folder named by `show_project` is shown for confirmation before its template is read, and declining reads nothing.
- [x] An alias is bound from the picker without leaving the screen and without a preselected entry. Custom fields appear. Title, notes, one-time-code and passkey fields do not.
- [x] A GPUI test binds three aliases across two entries and two environments and reads the resulting states from the screen.
- [x] A moved project, a missing field, a recycled entry and an expired entry each show a distinct state on the alias row.

#### 6.4 Add feedback, confirmation, copy actions and notification

<!-- files: crates/oxidevault-app/src/access/{ui,notify}.rs, crates/oxidevault-app/src/dialogs.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-11] [NFR-2] [DES-FLOW] -->

**Mode:** agent, with one attended criterion. **Depends on:** 6.3.

- [x] Revoke opens a confirmation that names the pair or binding. Cancel changes nothing, and a test asserts the journal is untouched.
- [x] Every save, revoke and failure shows a notice. A selected option carries a mark in addition to its shade.
- [x] Copy actions exist for the pair, `setup` and `run` lines and for a template line. A test enumerates every copy action on the screen and asserts that none can produce a field value, a pairing code or a token.
- [x] **Allow once** ignores input for 500 ms after a card appears, and a test clicks inside that window.
- [ ] Attended: a pending request raises a system notification on macOS arm64 and the window does not take focus. If an unsigned build cannot notify, record that and show a dock badge.

#### 6.5 Guide the CLI user and launch with a minimal child environment

<!-- files: crates/oxidevault-cli/src/**, crates/oxidevault-cli/tests/**, crates/oxidevault-app/tests/launch_e2e.rs, crates/oxidevault-app/tests/probes/** -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-2] [FR-4] [FR-9] [FR-10] [NFR-2] [DES-GUIDE] [DES-ENV] [DES-TEMPLATE] [DES-RUN] -->

**Mode:** agent. **Depends on:** 6.1.

- [x] `setup`, `status` and `--env` work against the scripted broker. `status --json` matches a schema fixture and contains no value.
- [x] On macOS the real CLI launch test compares child environment keys to the documented baseline plus the approved template keys. Set an unrelated synthetic credential and a runtime startup variable in the caller, check both are absent in the child and verify the caller retains its original environment. Test terminal I/O, Ctrl-C and child exit status under the same policy.
- [x] Every command prints help with one example, and the top-level help has a first-time section.
- [x] A subprocess test drives each terminal state and asserts the next-step text from [DES-GUIDE] on stderr and the unchanged exit status.
- [x] The waiting line appears once on stderr for `run` and for `agent workflow-status`, with and without a terminal.
- [x] `--env` with an invalid name fails before any file is opened.
- [x] `desktop unavailable` prints the socket path and the sandbox hint from [DES-GUIDE]. A subprocess test with the socket folder made unreachable asserts the text.

#### 6.6 Build the WXT extension and test for leaks in Chromium and Firefox

<!-- files: extensions/browser/**, crates/oxidevault-app/src/access/registration.rs, crates/oxidevault-native-host/src/main.rs, scripts/check.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-6] [FR-12] [NFR-2] [NFR-5] [DES-EXT] [DES-BROWSER] [DES-RELEASE] -->

**Mode:** agent, with one attended criterion. **Depends on:** 6.1.

- [x] The source is TypeScript in strict mode with typed envelopes. The Chromium build passes the existing unit tests and the browser smoke test, including the shadowed form property case.
- [x] The Firefox Manifest V3 build pairs and fills against the scripted helper in a real Firefox 153 or later, through its own harness. Every [DES-BROWSER] guarantee either holds on Firefox or the fill is refused there, and the journal records which, including the storage choice from [DES-EXT].
- [x] Run the [DES-BROWSER] leak cases and their positive controls on both Chromium and Firefox through the installed host and real desktop. Record a result per browser, scenario and surface; missing capture or marker detection in a negative case fails qualification.
- [x] The page function survives the production bundle unchanged in behaviour: the shadowed form property case passes on the built output of each target.
- [x] The desktop registers, repairs and removes a native host manifest for Chrome, Chromium, Edge and Firefox. It refuses a manifest it does not own in each folder. The host accepts the Chromium and Firefox argument forms and rejects any other.
- [x] The check script installs with scripts disabled, runs the preparation step, builds each target twice, compares the output and fails on a remote URL or a development client. The journal records the direct and transitive dependency counts.
- [ ] Attended: a real toolbar click in Chrome stable and in Firefox stable fills the synthetic login through the installed host.

#### 6.7 Rewrite the walkthrough and qualify again

<!-- files: fixtures/local-access/**, extensions/browser/README.md, crates/oxidevault-app/packaging/macos/Local-access.md -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-8] [FR-9] [FR-10] [FR-11] [FR-12] [NFR-4] [DES-FLOW] [DES-GUIDE] [DES-RELEASE] -->

**Mode:** attended. **Depends on:** 6.2, 6.3, 6.4, 6.5, 6.6.

- [x] The fixture guide is numbered steps that say which window each step happens in. The fixture has a second environment and three aliases.
- [ ] The automated qualification from 5.2 passes on the revised build. Repeat the 6.2 contention and cleanup tests, the 6.5 child-environment test and the 6.6 leak matrix on that revision. Record each result and its command. A missing browser collector or failed positive control leaves G6 open.
- [ ] The maintainer follows the guide from a clean profile to an approved `run` in each environment without help, and records where they hesitated.
- [x] The journal records the result per browser and for macOS arm64, and each [FR-8] to [FR-12] and [NFR-5] acceptance criterion with its evidence type.

### Phase 7: Interface and workflow revision

Phase 7 changes how the Phase 6 feature is presented and adds two capabilities the second hands-on run asked for: approval for a limited time and several projects at once. It adds no API to the vault core and no new dependency. The security-bearing work is 7.1 and 7.2; the rest is presentation over an unchanged release path.

Each agent-mode criterion is closed by a test in the listed files. A screen criterion is closed by a GPUI test that asserts structure and labels, never by a screenshot alone.

#### 7.1 Amend the contract for grants, project listing and structured status

<!-- files: crates/oxidevault-access/src/{protocol,history,template}.rs, crates/oxidevault-access/tests/{protocol,contract_v2}.rs, crates/oxidevault-access/tests/fixtures/** -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-15] [FR-17] [FR-18] [NFR-1] [DES-OUTPUT] [DES-GRANT] [DES-MULTI] [DES-WIRE] -->

**Mode:** agent. **Depends on:** G6 automated qualification.

- [ ] The protocol version rises. A `run` answer distinguishes `approved` from `granted` and carries the grant's expiry time and use number. Neither carries a grant identifier that a client could present later.
- [ ] `list_projects` returns project paths, environment names, alias names, keys and states for the open vault. It needs a terminal pair and is bounded in count and size.
- [ ] History gains kinds for grant created, grant used and grant ended with its reason.
- [ ] The status document gains `project`, `error` and `next_step`. A frozen JSON schema fixture covers every terminal state.
- [ ] A client label is 1 to 32 characters from the same grammar as an environment name. The fixture file lists accepted and rejected labels.

#### 7.2 Hold and enforce grants in the broker

<!-- files: crates/oxidevault-app/src/access/{mod,grants,launch,server,policy}.rs, crates/oxidevault-app/tests/{broker_negative,launch_e2e,grants}.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-18] [FR-7] [NFR-1] [NFR-2] [DES-GRANT] [DES-RUN] [DES-SESSION] -->

**Mode:** agent. **Depends on:** 7.1.

- [ ] A grant is created only by the desktop's own **Allow for…** action on a `run` request. No protocol message creates, extends or lists one.
- [ ] A request matches a grant only when pair, project, environment, template digest, program identity, argument list and binding set are all equal. A table-driven test changes each part in turn and asserts a new prompt.
- [ ] A grant ends at each event in [DES-GRANT]. One test per event asserts that the next request prompts and that the end is recorded with its reason.
- [ ] The lifetime is one of the four fixed options or a custom time of 5 minutes to 12 hours, validated in the broker and not only in the screen. It uses a monotonic clock, counts time asleep, and is not extended by use. The use and active-grant caps hold under concurrent requests.
- [ ] An unmarked grant ends when the vault locks, including an idle lock. No code path defers, shortens or prevents a lock because a grant exists; a test locks with held grants present and asserts the vault session is gone.
- [ ] A grant marked to keep working copies only its own bound values into a holder at approval. After lock, a memory-inspection test hook finds no other field value and no vault key in the process's secret containers.
- [ ] While locked, a request matching a held grant is released from the holder through the same intent, recheck and history steps. Every other request is answered `locked`, including a different argument from the same client, a fill, a pairing and a project request.
- [ ] A held grant ends at each event in [DES-GRANT], and its holder is wiped at that moment. The endpoint closes when the last holder ends while the vault is locked.
- [ ] The marker is set only by the desktop's own approval action and is recorded in history with the grant. No protocol message sets or reads it.
- [ ] Every use journals its intent before release, rechecks the plan and writes a history record. A failed history write refuses the use and ends the grant.
- [ ] No grant state is found in the journal, the lock file or any other file after creation, use and end. A restart leaves no grant.
- [ ] Pairing, add-project, fill and workflow-status requests prompt while a grant for the same pair and project is active.

#### 7.3 Restructure the local access screen

<!-- files: crates/oxidevault-app/src/access/ui.rs, crates/oxidevault-app/src/access/ui/{home,projects,clients,browsers,activity,guide}.rs, crates/oxidevault-app/tests/local_access_screen.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-13] [FR-14] [FR-17] [NFR-6] [DES-UX] [DES-SCREENS] [DES-MULTI] -->

**Mode:** agent. **Depends on:** 7.2.

- [ ] The home, project, clients, browsers and activity areas match the structure in [DES-SCREENS]: a status header with counts, the waiting and grants areas above the tabs, and a table in each tab. Each need in the [DES-UX] component table is met by the listed library component, and the journal records any substitution with its reason.
- [ ] The first-run stepper has a terminal track and a browser track. Each step's state comes from recorded state. Tests cover the two wrong states seen in the hands-on run: pairing shown as to do with a bound project, and project shown as to do after a browser-only setup.
- [ ] The stepper is not shown once a track is complete, and returns only from an explicit **Show setup guide** action.
- [ ] A project is shown by folder name with its home-relative path. The full path is in a tooltip.
- [ ] Every empty area names the next step and offers its copy action. Every disabled control states its reason.
- [ ] **Add project folder** adds several folders in turn without leaving the screen. Each folder is confirmed before its template is read.
- [ ] A browser that is not installed is listed under a collapsed group.

#### 7.4 Request cards, grants and hints

<!-- files: crates/oxidevault-app/src/access/ui/{requests,grants,bind,copy}.rs, crates/oxidevault-app/src/entry_detail.rs, crates/oxidevault-app/tests/{local_access_ui,local_access_screen}.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-13] [FR-14] [FR-17] [FR-18] [NFR-2] [NFR-6] [DES-SCREENS] [DES-GRANT] [DES-MULTI] -->

**Mode:** agent. **Depends on:** 7.3.

- [ ] The run card is a description list followed by a table of key and source. Program path, arguments and project path are shown whole. Control and bidirectional characters stay escaped.
- [ ] The run card offers **Deny**, **Allow for…** and **Allow once**. **Allow for…** lists 15 minutes, 30 minutes, 1 hour, 4 hours and **Custom…**, with no option preselected. Custom takes a number and a unit and rejects a time outside 5 minutes to 12 hours with a stated reason. Neither allow action accepts input for 500 ms. The timed action is absent, with its reason, when the grant cap is reached.
- [ ] The run card has the box **Keep working after the vault locks**, unticked by default, with the names of the keys that stay available. When it is unticked and the chosen lifetime is longer than the idle lock, the card states that the grant ends at lock and shows the idle lock time.
- [ ] The lock screen shows the count of grants still working and **Stop all**, which needs no password. It shows no project path, program or key name.
- [ ] At unlock, a report lists what ran under each held grant: command, count and times. It contains no field value.
- [ ] The fill card lists matching entries as a single-choice list with a mark. **Allow once** states why it is unavailable until one is chosen. The fill card has no timed action.
- [ ] The grants area lists each grant's project, environment, program, end time and use count, with **Stop**. A test enumerates every string on a grant row and asserts none is a field value.
- [ ] The bind panel shows entry, field and use as three labelled steps and a one-line summary of what the key will receive. A suggestion from another project is offered and never saved without the person's action.
- [ ] An entry's detail view lists the projects and aliases bound to it. Deleting or moving a bound entry warns first.
- [ ] **Pause project** refuses that project's requests and ends its grants. **Pause** on the header does the same for every project.

#### 7.5 CLI output, listing and client labels

<!-- files: crates/oxidevault-cli/src/{main,guide,status,render,client,run}.rs, crates/oxidevault-cli/tests/{guide,render,terminal_client}.rs, crates/oxidevault-cli/tests/fixtures/** -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-9] [FR-13] [FR-15] [FR-17] [NFR-6] [DES-OUTPUT] [DES-GUIDE] [DES-MULTI] -->

**Mode:** agent. **Depends on:** 7.1.

- [ ] `status`, `check` and `setup` print the sectioned, aligned layout in [DES-OUTPUT]. Golden-file tests cover every terminal state at 80 columns.
- [ ] Results go to standard output. The waiting line, errors, `Next:` and `Hint:` go to standard error. A test runs every command with each stream captured apart.
- [ ] With `--json`, standard output is exactly one JSON document in every state, including errors. It is indented on a terminal and one line when piped, and both validate against the schema fixture.
- [ ] `status --all` reports every environment declared in the folder. `projects` lists the open vault's projects. Neither output contains a field value.
- [ ] Colour is used only on a terminal and never with `NO_COLOR`. No state is conveyed by colour alone.
- [ ] `OXIDEVAULT_CLIENT=<label>` selects a per-session token file with the same owner and mode checks as the default. `pair` and `setup` show the label, and the desktop lists it.
- [ ] `run` reports whether the desktop approved the request or an active grant covered it, with the grant's end time and use number.
- [ ] Each command's `--help` shows a usage line, its flags and one example that works under the minimal child environment.

#### 7.6 Extension popup states

<!-- files: extensions/browser/entrypoints/popup/**, extensions/browser/lib/{state,messages}.ts, extensions/browser/tests/{extension.test,browser-smoke,firefox-smoke}.mjs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-13] [FR-16] [NFR-5] [NFR-6] [DES-POPUP] [DES-BROWSER] [DES-EXT] -->

**Mode:** agent. **Depends on:** 7.1.

- [ ] The popup header shows the OxideVault logo, and the toolbar icon is generated from the desktop's icon source at each required size.
- [ ] The popup is built from the components in [DES-POPUP] with one stylesheet and no added dependency. The lockfile's package count does not rise. Tokens follow the desktop theme and the browser's light or dark setting.
- [ ] The popup renders one state at a time from a single state function. A unit test covers every state in [DES-POPUP] and asserts its heading, explanation, primary action and hint.
- [ ] Every failure the fill path can return maps to a named state with a next step. No state shows a raw code alone.
- [ ] The popup shows the remaining approval time. Closing the popup does not cancel the request, because the browser closes a popup whenever it loses focus and the person must switch to the desktop to approve. The background keeps the request, and a reopened popup shows the waiting state. **Cancel**, navigation, a hidden or replaced document and the timeout end it, as in [DES-BROWSER].
- [ ] The popup contains no user name, password or entry title before an approved answer. The leak matrix from 6.6 passes unchanged on both builds.
- [ ] The popup is usable by keyboard alone, and each control has an accessible name.

#### 7.7 Many projects in one session

<!-- files: crates/oxidevault-app/src/access/{mod,store}.rs, crates/oxidevault-app/tests/{many_projects,local_access_setup_e2e}.rs, crates/oxidevault-cli/tests/terminal_client.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-17] [FR-7] [NFR-1] [DES-MULTI] [DES-SESSION] [DES-WIRE] -->

**Mode:** agent. **Depends on:** 7.2, 7.5.

- [ ] Five synthetic projects with five labelled clients each hold one pending request at once. Each is answered independently and none is answered `busy`.
- [ ] A sixth to eighth request queue in arrival order, and a ninth is refused with a message that names the limit.
- [ ] A binding of one project is never used for a request from another folder or environment. A table-driven test crosses every pair of the five projects.
- [ ] Pausing one project leaves the other four working. Revoking one client leaves the other four paired.
- [ ] The activity list filters by project and by client.

#### 7.8 Walkthrough and attended qualification

<!-- files: fixtures/local-access/**, extensions/browser/README.md, README.md, docs/specs/00-blueprint/blueprint.md, docs/security/threat-model.md -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-13] [FR-14] [FR-15] [FR-16] [FR-17] [FR-18] [NFR-6] [DES-UX] [DES-SCREENS] [DES-OUTPUT] [DES-POPUP] [DES-GRANT] [DES-MULTI] -->

**Mode:** attended. **Depends on:** 7.3, 7.4, 7.5, 7.6, 7.7.

- [ ] The walkthrough is rewritten for the new screens and is shorter than the revision 1.6 walkthrough. The browser part starts the login page and the test browser with one helper command.
- [ ] The threat model describes grants: what one covers, every event that ends one, what a grant that outlasts the lock holds in memory and for how long, and what a same-user process can and cannot do with one.
- [ ] The automated qualification from 6.7 passes on the revised build, with the grant, many-project and stream-separation suites added.
- [ ] The maintainer connects two projects and a browser from a clean profile using only what the screens and the CLI say, without opening the walkthrough, and records each point of hesitation.
- [ ] The maintainer marks a grant to keep working, locks the vault and the screen, and observes that the approved command still runs, that a changed argument is refused as locked, and that the report appears at unlock.
- [ ] The maintainer runs one command twenty times under a 15-minute grant, creates a custom grant, then changes one argument and observes a new prompt, then locks the vault and observes that the grant has ended.
- [ ] The maintainer confirms that each screen matches the structure in [DES-SCREENS] and that no state leaves them without a next step.

### Cross-Reference Index

| Task | Spec Requirement | Design Section |
| --- | --- | --- |
| 0.x | [FR-4], [FR-6], [FR-7], [NFR-1], [NFR-2], [NFR-4] | [DES-WIRE], [DES-SESSION], [DES-RUN], [DES-GITHUB], [DES-BROWSER], [DES-RELEASE], [DES-DEC], [DES-QUESTIONS] |
| 1.x | [FR-1], [NFR-1], [NFR-3] | [DES-ARCH], [DES-WIRE], [DES-TEMPLATE], [DES-SESSION] |
| 2.x | [FR-1], [FR-2], [FR-3], [FR-7], [NFR-1], [NFR-2], [NFR-3], [NFR-4] | [DES-TEMPLATE], [DES-WIRE], [DES-SESSION], [DES-ARCH] |
| 3.x | [FR-2], [FR-3], [FR-7], [NFR-1], [NFR-2] | [DES-SESSION], [DES-WIRE], [DES-ARCH], [DES-RELEASE] |
| 4.x | [FR-2], [FR-3], [FR-4], [FR-5], [FR-6], [FR-7], [NFR-1], [NFR-2] | [DES-TEMPLATE], [DES-RUN], [DES-GITHUB], [DES-BROWSER], [DES-SESSION], [DES-WIRE] |
| 5.x | [FR-1], [FR-2], [FR-4], [FR-5], [FR-6], [FR-7], [NFR-1], [NFR-2], [NFR-3], [NFR-4] | [DES-RELEASE], [DES-ARCH], [DES-RUN], [DES-GITHUB], [DES-BROWSER] |
| 6.x | [FR-2], [FR-3], [FR-4], [FR-6], [FR-8], [FR-9], [FR-10], [FR-11], [FR-12], [NFR-1], [NFR-2], [NFR-4], [NFR-5] | [DES-FLOW], [DES-GUIDE], [DES-ENV], [DES-EXT], [DES-WIRE], [DES-SESSION], [DES-TEMPLATE], [DES-BROWSER], [DES-RELEASE], [DES-RUN] |
| 7.x | [FR-7], [FR-9], [FR-13], [FR-14], [FR-15], [FR-16], [FR-17], [FR-18], [NFR-1], [NFR-2], [NFR-5], [NFR-6] | [DES-UX], [DES-SCREENS], [DES-OUTPUT], [DES-POPUP], [DES-GRANT], [DES-MULTI], [DES-WIRE], [DES-RUN], [DES-SESSION], [DES-GUIDE], [DES-BROWSER], [DES-EXT] |

<!-- SPRINT-SECTION-END: TASKS -->

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in this file. Do not add content below it. -->
<!-- Task execution log — append-only -->

| Date | Task | Action | Files Modified | Agent | Human |
| --- | --- | --- | --- | --- | --- |
| 2026-12-09 | Planning | Drafted requirements, design and acceptance tests | Sprint brief and journal | [x] | [ ] |
| 2026-12-09 | Design review | Traced desktop lifecycle, specified client protocols and decomposed implementation gates | Sprint brief and journal | [x] | [ ] |
| 2026-12-09 | Planning | Reviewed against comparable command runners; changed the proposed `run` launch model to a CLI-started child | Sprint brief, journal and feature candidates note | [x] | [ ] |
| 2026-12-09 | Planning | Reviewed against research, resolved ambiguous requirements, added Phase 0 probes and restructured tasks into parallel lanes | Sprint brief and journal | [x] | [ ] |
| 2026-12-09 | Pre-implementation review | Reconciled recipient guarantees, project scope, failure paths and qualification gates | Sprint brief and journal | [x] | [ ] |
| 2026-12-10 | Planning | Revised after the first hands-on run: project-first setup, CLI guidance, environments, screen grouping, and the extension on WXT with Firefox | Sprint brief and journal | [x] | [ ] |
| 2026-12-11 | 6.1 to 6.7 | Implemented Phase 6 with subagents, including the three v1.6 gates, ran the automated checks and an independent review; attended criteria and Firefox are open | Application worktree and journal | [x] | [ ] |
| 2026-12-11 | 6.4 to 6.7 | Verified the signed macOS development bundle, both Firefox versions, Chromium and the cross-OS extension builds. Attended acceptance and independent-host verification remain open. | Journal | [x] | [ ] |
| 2026-12-11 | Planning | Specified the child environment, per-pair approval limit and browser leak tests in revision 1.6 | Sprint brief and journal | [x] | [ ] |
| 2026-12-11 | Approval | Maintainer approved v1.6 Spec, Design and Tasks with the Phase 6 handoff | Sprint brief and journal | [x] | [x] |
| 2026-12-11 | Planning | Revised after the second hands-on run: interface principles and screen sketches for desktop, CLI and extension, approval for a limited time, several projects at once, and Phase 7 | Sprint brief and journal | [x] | [ ] |
| 2026-12-11 | Approval | Maintainer directed revision 1.7 and asked that the approved status be kept | Sprint brief and journal | [x] | [x] |
| 2026-12-12 | Planning | Added five grant lifetimes with a custom one, a component map for the desktop screen, and the logo and shadcn-style components for the extension | Sprint brief and journal | [x] | [ ] |
| 2026-12-12 | Decision | Maintainer decided that a grant may keep working after the vault locks, by opt-in, holding only its own values, with a 12-hour ceiling | Sprint brief and journal | [x] | [x] |

<!-- SPRINT-SECTION-END: SESSIONS -->
