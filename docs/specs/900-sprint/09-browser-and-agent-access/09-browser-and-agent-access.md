---
afx: true
type: SPRINT
status: Approved
owner: "@rixrix"
version: "1.4"
created_at: "2026-12-09T11:02:04.000Z"
updated_at: "2026-12-09T12:29:42.846Z"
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

### User Stories

#### Primary Users

A developer who keeps project credentials in a KDBX vault and works on one machine with the desktop open, a terminal, a local coding tool and a Chromium browser.

#### Stories

**As a** developer **I want** to start a project command with vault-backed environment values after one approval **so that** no credential is written to a project file or pasted into a terminal.

**As a** developer using a coding tool **I want** the tool to learn whether a build passed **so that** it never holds the GitHub token.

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

### Requirements

#### Functional Requirements

| ID | Requirement | Priority |
| --- | --- | --- |
| [FR-1] | Ship a separate Rust executable named `oxidevault-cli`. Keep `oxidevault` as the desktop entry point with unchanged arguments. The CLI reads no tool-specific configuration, so a local shell, editor terminal or coding tool uses the same commands and receives the same results. | Must Have |
| [FR-2] | `oxidevault-cli check` parses `.env.oxidevault` in the working directory. It reports each malformed declaration by line number and key without printing the value, and lists required aliases by name. When the CLI is paired, the desktop is running, the vault is unlocked and local access is enabled and not suspended, it reports each alias as `ready` or `missing`. Otherwise it reports `bindings: unchecked`. Use `offline` for an explicit offline check, `desktop unavailable` for an unreachable endpoint and `unpaired` for missing enrollment or rejected authentication. A connected authenticated peer can report `locked`, `disabled`, `busy` or `suspended`. Never infer vault state from a missing socket. `--offline` performs no IPC. A readiness answer never reads the field value. | Must Have |
| [FR-3] | In the desktop, create a binding for a project alias and purpose by choosing one entry and one eligible field. List, edit and revoke bindings locally. Authority comes only from desktop bindings. A project file declares names. It cannot create, widen or redirect a binding. | Must Have |
| [FR-4] | `oxidevault-cli run -- <command> [args...]` requests one release of template values to its paired terminal. The official CLI attempts the displayed command at most once. Approval authorizes disclosure to that pair; it cannot establish what a modified client executed. The prompt identifies the recipient as the paired terminal and shows the canonical project path, the resolved absolute executable path, the arguments, every template-supplied key and, for each bound key, the alias, entry title and field name. It never shows a field value. Denial, a missing binding, expiry, a plan that changed after the prompt or an unavailable desktop starts no child and returns a non-zero status. | Must Have |
| [FR-5] | `oxidevault-cli agent workflow-status --binding <alias> --ref <40-hex-sha>` requests the status of the one GitHub Actions workflow configured on that binding for that commit. The desktop prompt shows the repository, workflow and revision. After approval the caller receives only `status`, `conclusion` and an optional `failed_job` name. Distinguish an empty successful list, an ambiguous 404, explicit authentication or permission refusal, rate limiting and provider unavailability. A failing build is a successful lookup. | Must Have |
| [FR-6] | Pair a Chromium extension through explicit desktop consent. When the user clicks the extension action on a tab whose top-level document is HTTPS, the desktop offers the entries whose URL has the same scheme, host and effective port. V1 performs no subdomain or registrable-domain matching. The user selects an entry and approves in the desktop. The native host and paired extension transport the selected fields. The official extension writes them once into the approved document. Page scripts can read the values and respond to input events. OxideVault never initiates form submission. The desktop can revoke the pair. Qualify Google Chrome stable; run automation in Chromium. | Should Have |
| [FR-7] | Record each request in desktop-local access history with operation type, caller, scope, UTC time and outcome. Use opaque entry and local project/binding or origin identifiers for history. Resolve display labels on demand while the matching vault is open. Never persist entry titles. It excludes field values, arguments and child output. Outcome is one of `approved`, `delivered`, `failed`, `denied`, `expired`, `cancelled` or `unknown`. Keep the latest 500 completed records. | Must Have |

#### Non-Functional Requirements

| ID | Requirement | Target |
| --- | --- | --- |
| [NFR-1] | Authorisation | Only a paired client of the same OS user can request vault operations. Enrollment is limited to the explicit desktop pairing window. A terminal pair cannot request a fill and a browser pair cannot request a run or lookup. One approval permits one broker dispatch against one desktop session and one recipient. A purpose-limited provider operation fixes the API destination; an environment handoff authorizes the paired terminal to receive reusable values. Lock, vault switch, pair revocation, binding edit, disabling local access, idle suspension or the 60-second deadline invalidates every outstanding approval. Client traffic never counts as user activity for the idle timer. Software controlling the same OS account or an enrolled client is outside this protection. |
| [NFR-2] | Confidentiality and integrity | OxideVault never writes decrypted field values to project files, temporary files, history, diagnostics or test evidence. Approved recipients can retain values after delivery. Automated tests use synthetic data. Every operation in this sprint is read-only for the vault: KDBX bytes and unsaved editor state are unchanged afterwards. |
| [NFR-3] | Layering | KDBX access stays behind the desktop's existing vault service. CLI parsing, browser protocols, operating-system transport, provider access and approval policy live outside the UI-independent vault core. The CLI and native host link neither the vault core nor GPUI. |
| [NFR-4] | Platform gating | Local access is offered on an OS only after that platform's transport proof and qualification pass. On any other platform the desktop reports the feature as unavailable and opens no endpoint. Results are recorded per OS and architecture. |

### Acceptance Criteria

- [ ] [FR-1] [FR-2] [FR-3] From an editor terminal, check a sample template with `--offline`, observe a missing binding with the desktop connected, bind it, and repeat to observe `ready`. A typo identifies the offending line and key without showing the value.
- [x] [FR-4] Launch synthetic Rust and Python child programs through the real CLI and desktop. Each verifies its expected environment value internally and reports only success. Deny a second launch and verify the child never started.
- [ ] [FR-5] Exercise the GitHub lookup through actual local IPC against a controlled provider fixture. Denial results in zero provider requests. With a person present, compare an approved live lookup against the same run in GitHub, and record both results.
- [x] [FR-6] Drive a clean Chromium profile, registered native host, real desktop session, synthetic KDBX and local HTTPS form. Assert that the chosen fields fill once, the form remains unsubmitted and navigation during approval cancels the fill.
- [ ] [FR-7] [NFR-1] [NFR-2] Cover lock during dispatch, vault switch, revocation, idle with unsaved edits, duplicate requests, concurrent clients and stale approvals. Check vault bytes, editor content, client output and history for the expected outcomes.
- [x] [NFR-3] [NFR-4] With local access disabled, existing open, edit, save and lock behaviour is unchanged. Each OS and architecture is recorded as qualified, gated off or untested.

### Non-Goals (Out of Scope)

- Remote approval, unattended access to a personal vault and any pre-approved or timed grant. The store and grant gate must not prevent a capped standing grant later.
- An MCP server or any tool-specific adapter. The CLI is the only terminal client.
- Deployment triggers, provider writes and general credential proxying.
- Scrubbing or redacting child output. The prompt states that the approved child can read and print its values.
- TOTP codes, attachments, history versions and any vault write.
- Firefox, Safari, automatic form submission, subdomain matching, and qualification of Chromium-family browsers other than Chrome.
- Publishing the extension to a browser store.
- Biometric approval and verification of a caller's program identity or code signature.

### Open Questions

Each question has a proposed default that the tasks follow. Phase 0 supplies the evidence for maintainer decisions at G0, with the final browser inclusion decision reserved for G3. A disproved default returns the affected section to Draft.

| # | Question | Status | Blocking | Resolution |
| --- | --- | --- | --- | --- |
| 1 | Who starts the child for `run`: the CLI, which keeps the terminal, environment and signals of the caller, or the desktop, which keeps values out of the CLI and enforces the executable? | Open | No | Proposed: the CLI starts it after the desktop releases the approved values. Task 0.3 tests this on each OS. |
| 2 | Which platforms must be qualified to close the sprint? | Open | No | Proposed: at least macOS arm64. Every other target is qualified or gated off under [NFR-4]. |
| 3 | Should browser fill move to its own sprint? | Open | No | Proposed: keep it here as the last lane. Decide at gate G3. Tasks 0.4 and 4.4 and the browser rows of 5.1 and 5.3 move together. |
| 4 | Where does the history live, and does SQLite join the dependency set? | Open | No | Proposed: SQLite in the app-data directory. Task 0.2 compares it with an append-only file. |
| 5 | How does a `workflow_status` binding obtain the numeric repository and workflow IDs without an unapproved network request? | Open | No | Proposed: the user enters owner, repository and workflow file name. The first approved lookup pins the numeric IDs. A later mismatch returns `binding_changed`. |
| 6 | How is the development extension identified? | Open | No | Proposed: an unpacked build with a pinned manifest key and fixed ID. Store publication is a later decision. |
| 7 | Can the CLI reach the endpoint from inside the sandboxed shells of the target coding tools? | Open | No | Task 0.1 records the result per tool. The CLI reports `desktop unavailable` and fails closed where it cannot. |

### Dependencies

- Application baseline `7b7699d` or a descendant that contains Sprint 08.
- Maintainer approval of each new dependency selected in Phase 0: local IPC, store and HTTP client. The workspace already declares serialization and other dependencies. It has no direct local-broker transport, policy store or HTTP client selected for these workflows.
- An update to `docs/security/threat-model.md` in the application repository before release.
- A GUI-capable machine per target OS for attended qualification.
- A dedicated read-only GitHub test credential and a known repository, workflow and commit for the one live lookup.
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
4. Show **Deny** and **Allow once**. Default to Deny and disable duplicate clicks. Pending prompts form one first-in, first-out queue and only the head is visible. Bound queue residence to 60 seconds and separately limit the visible prompt to 60 seconds using a monotonic clock. Display the matched pair, project, recipient and effective operation from trusted state. Escape, window close, disconnect and timeout cancel. An argument may contain sensitive text; show escaped arguments locally and omit them from history.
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
| Frames | Local IPC v1: 4-byte little-endian byte length then UTF-8 JSON. Reject zero or over-64-KiB lengths before allocating. Apply the 64-KiB cap to the complete encoded response too. Preflight its size before consuming approval or sending any bytes; return `result_too_large` without partial release. Keep secret buffers short-lived. One outstanding operation per connection, eight pending per desktop, 60-second approval deadline. Version or capability mismatch closes the request. The native host translates Chromium's native-endian framing separately. |
| Routing | First messages establish version, peer and role. Terminal permits `check_bindings`, `launch`, `workflow_status`; browser permits `prepare_fill`, `redeem_fill`, `fill_ack`. Only the authenticated browser role can redeem a fill ticket. A terminal cannot invoke fill or receive a browser response. The terminal success responses carry metadata, operation results or, for `launch`, the approved environment values for one use. |
| Recovery | Store a bounded local transaction log with request ID, pair ID, operation, redacted scope, timestamp and outcome. Persist intent before side effects, record recipient receipt separately from downstream execution or DOM outcome. A partial write is a possible disclosure. An unmatched intent becomes unknown on restart. Reject replay and never reconstruct a runnable grant from the log. Rotate completed history to 500 records; retain unresolved intents until classified. Storage failure before dispatch yields zero side effects. |

Proposed default, confirmed or replaced by task 0.2: a transactional SQLite store under the desktop’s user-private app-data directory. The proposed tables are `peers(id, role, token_digest, revoked)`, `bindings(vault_id, project_id, alias, purpose, entry_id, field, destination, revision)` with a unique composite key on the first four columns, and `events(request_id, peer_id, operation, scope_summary, timestamp, state, recipient_outcome)`. Use a process-wide random request identifier inside the store; wire IDs are scoped to their connection. Serialize updates on one store worker, commit the intent durably before handoff, protect the database and any journal sidecars with the same OS permissions, and reject requests while policy storage is unavailable. Client/server peer checks must precede sending bearer material. User-private files do not defend against software already controlling the same OS account.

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
4. The CLI builds the child's environment from its own environment. Every template key overrides an inherited value of the same name. Reject template keys that redirect program loading: `PATH`, `LD_PRELOAD`, `LD_LIBRARY_PATH`, any `DYLD_` key, and on Windows `SystemRoot`, `PATHEXT` and `ComSpec`.
5. The official CLI acknowledges receipt, rechecks the canonical working directory and executable identity, then attempts the frozen argv once. On mismatch drop the values and report `plan_changed`. A pathname-based exec cannot guarantee immutable code or dependencies. On Unix it replaces itself with the child, so the terminal, signals and exit status belong to the child and the CLI's copy of the values is discarded. On Windows use the inherited console and propagate the child's exit status. Task 0.3 must demonstrate that the child receives Ctrl-C normally and that the wrapper survives long enough to report the exit.
6. The desktop records `delivered` on acknowledgement. This confirms receipt of the values, not a successful spawn. An optional `launch_failed` observation cannot erase that disclosure. Missing `launch_ack` leaves receipt `unknown` and must never trigger retransmission. A successful Unix exec cannot acknowledge post-exec success.

```rust
// Proposed run.rs boundary on Unix. `exec` returns only on failure.
fn start(plan: &ReleasedLaunch) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    std::process::Command::new(&plan.executable)
        .current_dir(&plan.cwd)
        .args(&plan.argv)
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

Run the macOS integration gate from the application checkout. The CLI stays independent of GPUI. The tests for desktop consent, readiness and child execution share the `local_access_ui` target. The provider transport fixture is compiled only in unit-test builds. For browser prerequisites, see the [extension verification guide](../../../../extensions/browser/README.md).

```sh
cargo build --locked -p oxidevault-cli -p oxidevault-app -p oxidevault-native-host
cargo test --locked -p oxidevault-access --test protocol --test local_transport
cargo test --locked -p oxidevault-cli --test check --test terminal_client
cargo test --locked -p oxidevault-core --test access_projection
cargo test --locked -p oxidevault-app --lib
cargo test --locked -p oxidevault-app --test local_access_ui --test broker_negative
cargo test --locked -p oxidevault-app --test browser_e2e -- --ignored
cargo test --locked -p oxidevault-native-host
rust-script scripts/check.rs --interop
```

Technical references: [GitHub workflow runs](https://docs.github.com/en/rest/actions/workflow-runs#list-workflow-runs-for-a-workflow), [attempt-specific jobs](https://docs.github.com/en/rest/actions/workflow-jobs#list-jobs-for-a-workflow-run-attempt), [Chromium document targeting](https://developer.chrome.com/docs/extensions/reference/api/scripting) and [native-host registration](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging).

### [DES-DEC] Key Decisions

| Decision | Reason |
| --- | --- |
| Separate CLI executable and headless parser | Preserves desktop launch behavior and lets CI validate a project without an unlocked vault. |
| Explicit environment release, API operation and browser fill | Each has a distinct recipient, approval prompt and permission. |
| Local approval with a narrow provider adapter | Supports a real build-status lookup without opening an inbound network service or exposing the token to the coding tool. |
| Qualify each installed host separately | A successful Rust build does not exercise browser registration, discovery or removal. |
| Single-use approval with no timed or reusable grant | A pair label is self-declared and a same-user process can imitate a client, so each operation needs its own decision. |
| Policy, pairs and history stored outside the KDBX | A copied vault grants nothing on another machine and stays a standard KDBX file for other clients. |
| The CLI starts the `run` child (proposed, pending task 0.3) | Real commands need the caller's environment, terminal and signals, as established command runners provide. The cost: the CLI holds the values briefly, and the desktop cannot enforce which program a modified client starts. The rejected alternative, a desktop-started child over pipes, enforces the executable but breaks interactive tools and most toolchains. |
| No output scrubbing | Comparable tools document their scrubbing as incomplete. An honest prompt is preferred to a partial control. |
| Contract first, then parallel lanes | Frozen fixtures and a scripted broker let the CLI, provider and browser lanes proceed without the desktop. |

### [DES-QUESTIONS] Open Technical Questions

| # | Question | Status | Resolved by |
| --- | --- | --- | --- |
| 1 | Which crate provides the socket, named pipe and peer checks without `unsafe` in the workspace, and on which OSes is it proven? | Open | 0.1 |
| 2 | Does a CLI-started child inherit the terminal, environment, signals and exit status correctly on each OS, including Windows where the CLI cannot replace itself? | Open | 0.3 |
| 3 | SQLite or an append-only file for policy and history, and which HTTP client for the provider adapter? | Open | 0.2 |
| 4 | Can the extension action be triggered by automation, or does the browser gate need an attended run? | Open | 0.4 |
| 5 | Can a GPUI foreground handler receive requests without holding a `Session` entity across a wait? | Open | 0.3 |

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
- [x] The journal names the selected crate, version, features and licence, and marks each OS as proven, failed or untested.

#### 0.2 Probe the store and review new dependencies

<!-- files: throwaway branch only; results in the sprint journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-7] [NFR-2] [DES-WIRE] [DES-GITHUB] [DES-DEC] -->

**Mode:** agent. **Depends on:** baseline only. **Answers:** Open Question 4.

- [ ] Kill the probe process between intent commit and outcome on each OS. On restart the intent is present and classified `unknown`. Kill it before the commit and no intent exists.
- [ ] Compare SQLite with an append-only file on build time, binary size, licence, file permissions of sidecar files and behaviour on a full disk.
- [x] Propose one HTTP client for the provider adapter with TLS verification on, redirects off and no ambient credentials. List its transitive dependencies and licences.
- [x] The journal holds one recommendation per dependency for maintainer approval.

#### 0.3 Probe foreground handoff and the launch model

<!-- files: throwaway branch only; results in the sprint journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-4] [DES-SESSION] [DES-RUN] [DES-QUESTIONS] -->

**Mode:** agent, with one attended macOS observation. **Depends on:** baseline only. **Answers:** Open Question 1.

- [x] A background listener hands a message to a GPUI foreground handler through a bounded channel without holding a `Session` entity across a wait. A full channel rejects the next message.
- [ ] A child started by the probe CLI runs `cargo`, `python3`, `node` and one interactive terminal program on each OS. It inherits the caller's environment with template keys overriding, receives Ctrl-C, and returns its own exit status to the calling shell.
- [ ] On Windows, where the CLI cannot replace itself, record console, Ctrl-C and exit-status behaviour. On Unix, confirm the CLI process no longer exists after the child starts.
- [x] The journal states whether the CLI-start model stands or the Design returns to Draft.

#### 0.4 Probe Chromium native messaging and automation

<!-- files: throwaway branch only; results in the sprint journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-6] [DES-BROWSER] [DES-RELEASE] [DES-QUESTIONS] -->

**Mode:** agent, with attended fallback. **Depends on:** baseline only. **Answers:** Open Questions 3 and 6.

- [ ] An unpacked MV3 extension with a pinned key keeps one extension ID across profiles and reaches a stub native host through a per-user registration on each OS.
- [x] `scripting.executeScript` returns a `documentId`. A same-origin reload produces a different one and a write targeted at the old one fails.
- [x] Automation triggers the extension action in a fresh Chromium profile without a person. If it cannot, the journal records the attended procedure that replaces it.

#### 0.5 Draft the threat-model change

<!-- files: sprint planning notes -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [NFR-2] [DES-DEC] -->

**Mode:** agent draft, maintainer review. **Depends on:** baseline only.

- [x] The draft states what an approval protects, what a same-user process can still do, what a launched child or a filled page retains, and that a pair label is unverified.
- [ ] Each statement cites the requirement or design rule that enforces it, or is marked as an accepted limit.

### Phase 1: Contract freeze

> Ref: [DES-ARCH], [DES-WIRE], [DES-TEMPLATE]. One owner. Starts after G0.

#### 1.1 Scaffold crates, modules and file ownership

<!-- files: Cargo.toml, Cargo.lock, crates/oxidevault-access/**, crates/oxidevault-cli/**, crates/oxidevault-native-host/**, crates/oxidevault-app/Cargo.toml, crates/oxidevault-app/src/lib.rs, crates/oxidevault-app/src/access/mod.rs, extensions/browser/manifest.json -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [NFR-3] [DES-ARCH] -->

**Mode:** agent. **Depends on:** G0.

- [ ] The workspace builds with three new crates and one compiling stub file for every module a later task owns: CLI `check`, `check_online`, `pair`, `run` and `agent`; desktop `access/{ui,policy,store,broker,readiness,launch,github,fill,registration}.rs`.
- [ ] Every dependency approved at G0 is declared and locked here. `cargo tree -p oxidevault-cli` and `cargo tree -p oxidevault-native-host` show neither GPUI nor the vault core. The core builds alone.
- [x] `oxidevault <fixture-path>` still opens the desktop and `oxidevault-cli --help` lists the five commands. `scripts/check.rs` passes.

#### 1.2 Freeze protocol types, codes and fixtures

<!-- files: crates/oxidevault-access/src/{protocol,codes,testing}.rs, crates/oxidevault-access/tests/fixtures/**, crates/oxidevault-access/tests/protocol.rs, crates/oxidevault-app/src/access/mod.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [DES-WIRE] [DES-TEMPLATE] [DES-SESSION] -->

**Mode:** agent. **Depends on:** 1.1.

- [x] Typed requests and responses exist for `check_bindings`, `launch`, `workflow_status`, `prepare_fill`, `redeem_fill` and `fill_ack`, plus connection-bound `launch_ack` and optional `launch_failed` observations, with strict decoding. One fixture pair per operation and one per stable error code round-trips in `cargo test --locked -p oxidevault-access --test protocol`.
- [ ] One table maps every error code to a CLI exit status and every request state to its allowed successors. A test rejects an unmapped code.
- [ ] A scripted broker behind a `test-util` feature replays fixtures over an in-memory connection. It ships in no release binary.
- [ ] The desktop `access/mod.rs` declares the prepared-operation types that `launch.rs`, `github.rs` and `fill.rs` accept. The coordinator records the frozen fixture revision in the journal.

### Phase 2: Foundations

> Ref: [DES-TEMPLATE], [DES-WIRE], [DES-SESSION], [DES-ARCH]. Five lanes start at G1 and share no file.

#### 2.1 Parse the template and check it offline

<!-- files: crates/oxidevault-access/src/template.rs, crates/oxidevault-cli/src/check.rs, crates/oxidevault-cli/tests/check.rs, crates/oxidevault-cli/tests/fixtures/** -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-2] [DES-TEMPLATE] -->

**Mode:** agent. **Depends on:** G1.

- [x] `cargo test --locked -p oxidevault-cli --test check` runs the built binary in a fresh temporary directory with no endpoint present. It asserts exact output and exit status for the example, duplicate keys, mixed-case aliases, missing braces, an embedded reference, an empty literal, a value containing `=`, CRLF, NUL, a 64 KiB + 1 file and 129 assignments.
- [x] A malformed line reports its line number and key. A test places a marker in the value and asserts the marker is absent from stdout and stderr.

#### 2.2 Build the transport, framing and pairing

<!-- files: crates/oxidevault-access/src/{frame,client,server,pairing,credential}.rs, crates/oxidevault-access/src/transport/**, crates/oxidevault-access/tests/local_transport.rs, crates/oxidevault-cli/src/pair.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [NFR-4] [DES-WIRE] -->

**Mode:** agent. **Depends on:** G1 and the 0.1 decision.

- [ ] `cargo test --locked -p oxidevault-access --test local_transport` runs separate client and listener processes over a real socket or pipe. It rejects unpaired, wrong-role, oversized, zero-length, truncated, unknown-version and replayed frames before any request reaches the handler.
- [x] Pairing completes only inside an open two-minute window, shows the same comparison code at both ends and stores the bearer in a user-private file. A concurrent request cannot substitute another enrollment connection. A second profile cannot authenticate with its own empty store. An abandoned enrollment closes. A revoked pair is refused after a listener restart.
- [ ] A second listener leaves the first serving its client. The limits of one operation per connection and eight pending per desktop are enforced.
- [ ] A platform without a passing proof from 0.1 compiles with the transport disabled and reports `unavailable`.

#### 2.3 Build the policy and history store

<!-- files: crates/oxidevault-app/src/access/store.rs, crates/oxidevault-app/tests/local_access_store.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-7] [NFR-2] [DES-WIRE] -->

**Mode:** agent. **Depends on:** G1 and the 0.2 decision.

- [ ] Pairs, bindings and events persist across reopen in a disposable directory. The binding key is unique on vault, project, alias and purpose. An unknown store version, a corrupt file and a failed atomic update each return a distinct error and leave the previous binding active.
- [x] An intent commits durably before the store reports ready-to-dispatch. An unmatched intent becomes `unknown` on reopen and never yields a runnable grant. Completed history rotates at 500 records and unresolved intents are retained.
- [x] The store files and sidecars are readable by the owner only. A test asserts that no column receives a field value, an argument or child output.

#### 2.4 Add the read-only vault projection

<!-- files: crates/oxidevault-core/src/{service,entries}.rs, crates/oxidevault-core/tests/access_projection.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-2] [NFR-3] [DES-ARCH] -->

**Mode:** agent. **Depends on:** G1.

- [x] The service answers whether an entry and field are eligible without returning the value, returns one eligible field value by entry and field identifier, and returns eligible candidate IDs, titles and URLs. The desktop owns URL normalization and matches scheme, host and effective port. Recycled entries, expired entries, TOTP, attachments and history versions are refused.
- [x] None of the new calls is a write. A synthetic KDBX hashes identically before and after every call, including on a read-only file.
- [ ] The core gains no dependency and no knowledge of requests, origins or permissions. Test exact HTTPS origin matching and wrong-port exclusion in the desktop layer. `cargo tree -p oxidevault-core` is unchanged apart from the version.

#### 2.5 Implement the grant gate and policy state machine

<!-- files: crates/oxidevault-app/src/access/policy.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [NFR-1] [DES-SESSION] [DES-WIRE] -->

**Mode:** agent. **Depends on:** G1.

- [x] The one-use gate from the design passes its replay, cross-peer, stale-epoch and exact-expiry tests with an injected monotonic clock and no GPUI dependency.
- [ ] Every transition in `received → pending → committed → delivered/failed/unknown` and each pre-dispatch terminal state has a test. Lock, switch, revocation, binding edit, disable and idle suspension each cancel every uncommitted request.
- [x] Pending prompts form one first-in, first-out queue with one visible prompt. A ninth pending request and a second request on one connection are refused with their stable codes.

### Phase 3: Desktop broker

> Ref: [DES-SESSION], [DES-WIRE]. 3.1 and 3.2 run in parallel at G2. 3.3 follows both.

#### 3.1 Wire the broker to the session lifecycle

<!-- files: crates/oxidevault-app/src/{app,session,idle}.rs, crates/oxidevault-app/src/access/{broker,readiness}.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-2] [NFR-1] [NFR-2] [DES-SESSION] [DES-ARCH] -->

**Mode:** agent. **Depends on:** 2.2, 2.4, 2.5.

- [ ] The root view owns the broker for the window lifetime. The listener starts only while local access is enabled for the open vault and stops on disable. Blocking disk, network and pipe I/O stay off the GPUI thread.
- [ ] Each unlock gets a new epoch. `Session::leave`, save, recovery copy and format upgrade invalidate the old epoch before the service is released. A late response from an old epoch reaches no client.
- [ ] A request never focuses the window or touches `Activity`. The idle deadline is checked at intake and at dispatch. After it elapses, access stays suspended until an explicit resume, including with a dirty editor.
- [x] `check_bindings` answers `ready` or `missing` from the store and the projection without fetching a value.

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

- [x] A protocol client in the harness must obtain real readiness over the OS transport, independently of the later CLI command in 4.1. The shared harness opens a disposable vault, registers an isolated endpoint, spawns the built CLI under a clean environment and drives the same approval controls the application uses. No IPC method can approve a request.
- [ ] `cargo test --locked -p oxidevault-app --test local_access_ui` pairs, binds, quits, reopens and revokes through GPUI. Two simultaneous requests never share a button target.
- [ ] With a controlled clock, test before, at and after the idle deadline without waiting for the background poll, including dirty edits. After resume the original draft saves and reopens.
- [ ] Hold dispatch at a barrier, then lock, switch vault, revoke, edit the binding, start save, recovery or upgrade, or disconnect. Each yields zero downstream side effects. A failed intent write yields zero dispatches. A restart after intent records `unknown` and replays nothing.

### Phase 4: Client workflows

> Ref: [DES-RUN], [DES-GITHUB], [DES-BROWSER]. Four lanes share no file. Each consumes the 3.3 harness without editing it.

#### 4.1 Report binding readiness from the CLI

<!-- files: crates/oxidevault-cli/src/check_online.rs, crates/oxidevault-app/tests/check_e2e.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-2] [FR-3] [DES-TEMPLATE] -->

**Mode:** agent. **Depends on:** 2.1, 2.2; real-desktop criteria need G3.

- [x] `cargo test --locked -p oxidevault-app --test local_access_ui` shows `missing` with status 3, then `ready` with status 0 after binding through the desktop controls.
- [ ] An absent listener yields only `desktop unavailable`. Test a more detailed state only for an authenticated, connected peer. Bind the same alias in two projects and verify each resolves only its own binding; refuse a third unregistered project. `--offline` opens no connection, asserted by an endpoint that fails the test on connect.

#### 4.2 Deliver the terminal run workflow

<!-- files: crates/oxidevault-cli/src/run.rs, crates/oxidevault-app/src/access/launch.rs, crates/oxidevault-app/tests/launch_e2e.rs, crates/oxidevault-app/tests/probes/** -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-3] [FR-4] [FR-7] [NFR-2] [DES-TEMPLATE] [DES-RUN] [DES-SESSION] -->

**Mode:** agent. **Depends on:** 2.1, 2.2, the 0.3 decision; real-desktop criteria need G3.

- [x] `cargo test --locked -p oxidevault-app --test local_access_ui` drives the built CLI against the desktop broker with synthetic Rust and Python probes. It asserts the value and argv inside the child, a sentinel file on Allow, no sentinel on Deny, an inherited caller variable, a template key overriding an inherited one, and the exact exit status.
- [ ] Replace the template, then the executable, between prompt and dispatch. Neither spawns. A repeated approved request ID produces one sentinel. Test exec failure after confirmed receipt, an oversized encoded bundle and disconnect mid-reply. Verify disclosure history separately from process outcome.
- [ ] A loader-redirecting key in the template and a non-Unicode argument each fail before the prompt with a prefixed CLI diagnostic. An interactive probe run under a pseudo-terminal reads a line and exits with its own status.
- [ ] Captured CLI diagnostics, desktop diagnostics and history contain no synthetic marker, argument or child output. The CLI writes no value to disk.

#### 4.3 Deliver the workflow-status lookup

<!-- files: crates/oxidevault-cli/src/agent.rs, crates/oxidevault-app/src/access/github.rs, crates/oxidevault-app/tests/workflow_status.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-5] [FR-7] [NFR-1] [DES-GITHUB] [DES-SESSION] [DES-WIRE] -->

**Mode:** agent. **Depends on:** 2.2, the 0.2 decision; real-desktop criteria need G3.

- [ ] `cargo test --locked -p oxidevault-app --lib workflow_status` uses an injected transport that only the test harness can substitute. It counts requests and checks exact paths, the presence of the auth header and the three permitted result fields.
- [ ] Cases: older attempts, a different repository or SHA in a response, the five-page limit returning `incomplete`, a redirect, a timeout, rate limiting, no run, an inaccessible run, a job name containing the credential, and a pinned ID that no longer matches returning `binding_changed`, an empty first lookup leaving IDs unset, and competing first-use writes to the same binding revision.
- [ ] Denial, lock or suspension before dispatch makes zero provider requests. The production adapter exposes no route other than the two GET paths in the design.

#### 4.4 Deliver Chromium pairing and fill

<!-- files: extensions/browser/**, crates/oxidevault-native-host/src/**, crates/oxidevault-native-host/tests/**, crates/oxidevault-app/src/access/fill.rs, crates/oxidevault-app/tests/fill_broker.rs -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-6] [FR-7] [NFR-1] [DES-BROWSER] [DES-WIRE] [DES-SESSION] -->

**Mode:** agent, or attended where 0.4 found the gesture cannot be automated. **Depends on:** 2.2, 2.4, the 0.4 decision and the G3 browser decision.

- [ ] Unit tests cover native-message frame parsing, length validation before allocation and origin matching on scheme, host and effective port. `broker_negative` checks that a terminal pair cannot call a fill operation and a browser pair cannot call `launch` or `workflow_status`.
- [x] A named browser harness under `extensions/browser/tests/` records browser build, extension ID and host version. The real extension in an isolated Chromium profile, with a registered native host, a temporary CA for a local HTTPS form and a real desktop session, fills the selected username and password once. The form is not submitted. Logs and extension storage hold no synthetic marker.
- [ ] No fill occurs for a wrong effective port, a same-origin reload, a changed form action, replaced inputs, an iframe, a stale ticket or a revoked pair. A lost acknowledgement after delivery records `unknown`.
- [x] Browser tracing, video and screenshots are off while synthetic markers are present.

### Phase 5: Packaging and qualification

> Ref: [DES-RELEASE]. Serial. Starts at G4.

#### 5.1 Package the helpers and browser registration

<!-- files: scripts/mac-bundle.rs, scripts/package-desktop.rs, crates/oxidevault-app/packaging/**, crates/oxidevault-app/src/access/{registration,ui}.rs, .github/workflows/platform-builds.yml -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-6] [NFR-4] [DES-RELEASE] [DES-ARCH] -->

**Mode:** agent for build scripts, attended for installed artifacts. **Depends on:** G4.

- [ ] For the retained browser lane, ship a version-matched unpacked extension with its stable manifest key and per-user setup instructions. Test installation from those shipped files. Each package stages the required binaries: the macOS Universal bundle, the Linux `.deb` and portable archive, and the Windows installer and portable archive.
- [x] Register, repair and remove actions write per-user native-host registration from the current installation path, keep an ownership marker and never remove another installation's registration.
- [x] Local access is off after a fresh install. A failed host registration leaves the desktop and `check --offline` usable. A platform gated off under [NFR-4] shows the feature as unavailable.

#### 5.2 Run the automated qualification

<!-- files: scripts/check.rs, docs/security/threat-model.md -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-1] [FR-2] [FR-4] [FR-5] [FR-7] [NFR-1] [NFR-2] [NFR-3] [DES-ARCH] [DES-RELEASE] -->

**Mode:** agent. **Depends on:** 5.1.

- [ ] `scripts/check.rs` and every command in the design's integration gate pass from a clean checkout-specific target directory. A fixture setup failure fails its test.
- [x] A disposable KDBX hashes identically before and after every read-only flow. With local access disabled, the existing open, edit, save, reopen, lock and idle suites pass unchanged.
- [ ] The approved threat-model text from 0.5 is in `docs/security/threat-model.md`. Record the revision that contains the reviewed text.

#### 5.3 Complete the attended qualification and evidence record

<!-- files: sprint verification journal -->
<!-- @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-4] [FR-5] [FR-6] [NFR-4] [DES-RUN] [DES-GITHUB] [DES-BROWSER] [DES-RELEASE] -->

**Mode:** attended. **Depends on:** 5.2.

- [ ] Run the package matrix from the design on each target OS and architecture, including the moved portable directory and the two-installation unregister case.
- [ ] Run the sample project from an editor terminal and from each target coding tool. Record the observed output without credentials and whether the tool's sandbox reached the desktop.
- [ ] Run one live lookup with the dedicated read-only test credential. Select the reference run independently by repository, workflow and SHA and verify the expected attempt with `gh run view <id> --attempt <n>`. Compare the permitted result fields. Keep run ID and attempt in the attended test record only. Record fixture and live outcomes separately.
- [ ] Perform one fill in Google Chrome stable with a real toolbar click.
- [x] The journal records base revision, OS and architecture, versions, commands, pass, fail or untested, and evidence type: unit, subprocess, GPUI, real browser, installed artifact or live provider.

### Cross-Reference Index

| Task | Spec Requirement | Design Section |
| --- | --- | --- |
| 0.x | [FR-4], [FR-6], [FR-7], [NFR-1], [NFR-2], [NFR-4] | [DES-WIRE], [DES-SESSION], [DES-RUN], [DES-GITHUB], [DES-BROWSER], [DES-RELEASE], [DES-DEC], [DES-QUESTIONS] |
| 1.x | [FR-1], [NFR-1], [NFR-3] | [DES-ARCH], [DES-WIRE], [DES-TEMPLATE], [DES-SESSION] |
| 2.x | [FR-1], [FR-2], [FR-3], [FR-7], [NFR-1], [NFR-2], [NFR-3], [NFR-4] | [DES-TEMPLATE], [DES-WIRE], [DES-SESSION], [DES-ARCH] |
| 3.x | [FR-2], [FR-3], [FR-7], [NFR-1], [NFR-2] | [DES-SESSION], [DES-WIRE], [DES-ARCH], [DES-RELEASE] |
| 4.x | [FR-2], [FR-3], [FR-4], [FR-5], [FR-6], [FR-7], [NFR-1], [NFR-2] | [DES-TEMPLATE], [DES-RUN], [DES-GITHUB], [DES-BROWSER], [DES-SESSION], [DES-WIRE] |
| 5.x | [FR-1], [FR-2], [FR-4], [FR-5], [FR-6], [FR-7], [NFR-1], [NFR-2], [NFR-3], [NFR-4] | [DES-RELEASE], [DES-ARCH], [DES-RUN], [DES-GITHUB], [DES-BROWSER] |

<!-- SPRINT-SECTION-END: TASKS -->

<!-- SPRINT-SECTION-START: SESSIONS -->

## 4. Work Sessions

<!-- IMPORTANT: This section MUST remain the LAST section in this file. Do not add content below it. -->
<!-- Task execution log — append-only -->

| Date | Task | Action | Files Modified | Agent | Human |
| --- | --- | --- | --- | --- | --- |
| 2026-12-09 | Sprint review | Reviewed the specification, design and tasks for implementation | Sprint brief | [x] | [x] |
| 2026-12-10 | macOS implementation | Exercised the terminal, workflow adapter and browser against the desktop | [End-to-end evidence](journal.md#lca-d002--macos-end-to-end-evidence) | [x] | [ ] |

<!-- SPRINT-SECTION-END: SESSIONS -->
