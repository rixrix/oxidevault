---
afx: true
type: JOURNAL
owner: "@rixrix"
created_at: "2026-12-09T12:06:07.392Z"
updated_at: "2026-12-11T13:30:00.000Z"
tags: ["09-browser-and-agent-access", "journal"]
---

# Sprint 09 verification

<!-- prefix: LCA -->

## LCA-D001 — Implementation baseline

The maintainer approved the specification, design and task plan for a macOS-first implementation. Application baseline is `7b7699d`. This journal records qualification separately from design approval.

## Local security decisions

The terminal starts the child with its existing terminal, working directory and environment. A supervised macOS pseudoterminal exercise verified Ctrl-C and exit-status propagation. The desktop retains the GitHub token and approves each read against the configured repository, workflow file and revision.

The store uses versioned, owner-only append transactions and atomic compaction. In disposable process-termination probes, SQLite and the append log both recovered a durably committed intent. Neither recovered an uncommitted intent. The append implementation uses the existing serialization and temporary-file dependencies. A recovered intent has an unknown receipt and cannot authorize another operation.

The macOS broker uses the safe `nix` peer-credential API. The HTTPS adapter uses `ureq` 3.5.0 with rustls, certificate validation, fixed GitHub API routes and disabled redirects and ambient proxies. No networking or browser dependency was added to the vault core.

## HTTPS dependency review

The macOS arm64 dependency tree for `ureq` was read from the lockfile. The table includes build dependencies. The distributed notices include the newly required library and root-certificate licences. [Third-party notices](../../../../THIRD_PARTY_NOTICES.txt)

| Declared licence | Crates and versions |
| --- | --- |
| (MIT OR Apache-2.0) AND Unicode-3.0 | unicode-ident 1.0.27 |
| Apache-2.0 AND ISC | ring 0.17.14 |
| Apache-2.0 OR ISC OR MIT | rustls 0.23.48 |
| Apache-2.0 OR MIT | zeroize 1.9.2, zeroize_derive 1.5.0 |
| BSD-3-Clause | subtle 2.6.1 |
| CDLA-Permissive-2.0 | webpki-roots 1.0.12 |
| ISC | rustls-webpki 0.103.17, untrusted 0.9.0 |
| MIT | bytes 1.12.2 |
| MIT OR Apache-2.0 | base64 0.23.1, cc 1.13.0, cfg-if 1.0.5, find-msvc-tools 0.1.17, getrandom 0.2.17, http 1.6.0, httparse 1.10.1, itoa 1.0.19, libc 0.2.191, log 0.4.35, once_cell 1.21.4, percent-encoding 2.3.2, proc-macro2 1.0.107, quote 1.0.47, rustls-pki-types 1.16.0, serde_core 1.0.229, shlex 2.0.1, syn 2.0.119, ureq 3.5.0, ureq-proto 0.6.5, utf8-zero 0.8.1 |

The existing `nix` 0.32.0 dependency supplies peer credentials and direct process execution on macOS under the MIT licence. `tempfile` supplies owner-private staging and atomic replacement. The vault core retains its existing dependency graph.

## LCA-D002 — macOS end-to-end evidence

Platform was macOS 26.6.1 on Apple silicon, using Rust 1.100.1. Tests used disposable vaults and private client profiles. The desktop ran in a GPUI test window. The terminal and native messaging host were separately compiled executables.

| Flow | Observed result |
| --- | --- |
| Terminal | Compared pairing codes on both sides, approved a pair, bound a project through the desktop and observed readiness. Approved Rust and Python children verified the synthetic value internally. The Rust child checked its arguments and environment override and returned 17. The Python child checked its inherited environment and returned 29. Denial or replacing the project template or executable produced no child. |
| Session and storage | Lock, save handoff, vault switch and idle with unsaved work invalidated pending authority. Moving the journal immediately before Allow produced no child or stdout. Reopening classified the unmatched intent as unknown. |
| Workflow lookup | The real CLI paired over the macOS socket. Denial produced zero provider calls. An approved fixture lookup returned build status and pinned the repository and workflow IDs. The next request used the numeric workflow ID. A changed repository ID produced no result. |
| Live HTTPS | The production adapter sent one GET to the public GitHub API with a deliberately invalid synthetic bearer. The adapter reported authentication failure. A successful comparison against a live run with a dedicated read-only credential remains open. |
| Browser | Chrome for Testing 156.0.8078.4 and installed Google Chrome stable 158.0.8127.108 loaded the fixed-ID extension in isolated profiles. Chromium's toolbar-action automation granted active-tab access. The compiled native host reached the real desktop, pairing codes matched and an approved entry filled once. No form submission occurred. Same-origin navigation during approval left the replacement form empty. Vault bytes were unchanged. |
| Browser recovery and audit | On stable, the extension's service worker was stopped and restarted. Pairing persisted. Extension local storage contained the pairing bearer only, with no vault field markers in local, session or sync storage. No markers were found in policy history. Closing a native connection after receiving fields and before acknowledgement recorded an unknown result. |
| Packaging | The Apple silicon development bundle contained the desktop, CLI, native host and unpacked extension. Moving it on the same volume to a path with spaces preserved offline CLI and native-host discovery in a disposable profile. A separate disk image assembled from synthetic Intel and Apple silicon binaries was mounted read-only and verified for both slices, code signatures and checksums. Native Intel execution remains untested. |

### Reproduce the automated runs

From the checkout, run the repository gate and the opt-in browser and provider checks. Browser prerequisites and executable overrides are described in the [extension verification guide](../../../../extensions/browser/README.md).

```sh
rust-script scripts/check.rs --interop
cargo build --locked -p oxidevault-native-host
cargo test --locked -p oxidevault-app --test browser_e2e -- --ignored
cargo test --locked -p oxidevault-app --lib public_api_rejects_the_synthetic_credential -- --ignored
```

### Qualification status

| Target | Status |
| --- | --- |
| Apple silicon macOS, development build | Available for local testing. Same-user peer checks passed with real processes. The managed coding shell blocked local socket access. A genuine second-account refusal still requires a multi-account runner. |
| Apple silicon macOS, production build | Broker disabled pending full qualification. |
| Intel macOS, Windows and Linux | Connected access gated off. Portable offline template checking is implemented. Native connected qualification remains open. |
| Attended checks | A physical Chrome toolbar click, editor-terminal and coding-tool matrix, live authenticated workflow comparison and human review of the desktop prompts remain open. |

Use the [synthetic terminal walkthrough](../../../../fixtures/local-access/README.md) for the first manual test.

## LCA-D003 — Final checks and remaining work

The repository gate passed with **361 workspace tests** and **328 KDBX interoperability checks**. It included locked builds, strict Clippy, rustdoc, Rust and Markdown formatting, Markdown lint and shell lint. Six tests are opt-in. The four core opt-ins passed, including the 5,000-entry fixture. The browser and live invalid-credential checks also passed separately. Three Node extension unit tests passed.

The packaged desktop opened a native, visible macOS window for a disposable copy of the interoperability vault. The local endpoint stayed closed at launch, and the vault file remained byte-identical on exit. Chrome stable completed the full fill, navigation, restart and audit checks using the native host from the preview bundle.

The Apple silicon preview is suitable for manual testing. Release qualification remains open for the attended items above and for the foreground I/O requirement in task 3.1. Policy fsync and project filesystem rechecks currently run on the desktop thread and can delay interaction on slow storage. The managed-shell and second-account limits have separate rows above.

## LCA-D004 — Workflow revisions 1.5 to 1.7

2026-12-11, macOS arm64, branch `feat/sprint-09-local-access`.

Two hands-on runs of the development build changed the plan. The first showed that approval worked and setup did not. Revisions 1.5 and 1.6 answered it with Phase 6: setup that starts from the project, guided CLI commands, environments, a minimal child environment for `run`, one pending approval per client, and the extension rebuilt in TypeScript with Chromium and Firefox targets. Phase 6 is implemented on this branch.

| Check on the Phase 6 tree | Result |
| --- | --- |
| `scripts/check.rs` | Passed. 482 Rust workspace tests passed, none failed, eight ignored by the default run. 25 extension tests passed. |
| Chromium 151 through the packaged native host | Fill, denial and in-flight navigation passed with synthetic data. |
| Firefox 153.0.4 and 162.0 through the packaged native host | Pairing, fill and the leak checks passed with synthetic data. |
| Maintainer walkthrough on the signed development bundle | Completed through the Chrome fill. Firefox was not part of the attended run. |

The second run covered the terminal workflow, both environments, revocation and the Chrome fill. The mechanics held and the presentation did not: screens were flat lists of text, the setup guide showed wrong step states, terminal output had no structure, `status --json` printed text after the JSON document, and every run needed a click.

Revision 1.7 adds Phase 7. It restructures the desktop screen, the CLI output and the extension popup around standard controls, clear grouping, labels and a visible next step, with screen sketches in the Design section. It adds listing commands, several projects served by one vault, and approval of one exact command plan for a limited time. Phase 7 is planned and not implemented.

Revision 1.8, on 2026-12-12, gives a time-limited approval five lifetimes (15 minutes, 30 minutes, 1 hour, 4 hours and a custom time up to 8 hours), maps each part of the desktop screen to a component of the interface library, and gives the extension popup the logo and a small set of standard components. Revision 1.9 settles how a long approval meets the idle lock. The vault lock is never deferred. A person may mark an approval to keep working after the vault locks; it then holds only the values of its own bindings, apart from the vault, for at most 12 hours, and can be stopped from the lock screen without a password.

Open items: the attended checks of gates G6 and G7, an extension build comparison on a second machine, and release qualification on platforms other than macOS arm64.
