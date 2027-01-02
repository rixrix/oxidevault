<p align="center">
  <img src="docs/assets/oxidevault-logo.svg" width="112" height="125" alt="">
</p>

<h1 align="center">OxideVault</h1>

<p align="center">
  A local KDBX vault for people, terminals, coding agents and browsers.
</p>

<p align="center">
  <a href="https://github.com/rixrix/oxidevault/releases/latest"><img alt="Latest release" src="https://img.shields.io/badge/download-latest-176b63"></a>
  <a href="https://github.com/rixrix/oxidevault/actions/workflows/platform-builds.yml"><img alt="CI on main" src="https://github.com/rixrix/oxidevault/actions/workflows/platform-builds.yml/badge.svg?branch=main"></a>
  <a href="docs/agents/testing.md#vault-core-line-coverage"><img alt="Vault core coverage report" src="docs/assets/core-coverage.svg"></a>
  <a href="https://agenticflowx.github.io/"><img alt="Built with AgenticFlowX" src="https://img.shields.io/badge/built%20with-AgenticFlowX-a9441a"></a>
  <a href="AI-DECLARATION.md"><img alt="AI declaration, auto" src="https://img.shields.io/badge/AI%20declaration-auto-6554a4"></a>
  <a href="LICENSE"><img alt="MIT licence" src="https://img.shields.io/badge/license-MIT-52606d"></a>
</p>

<p align="center">
  <a href="#getting-started">Get started</a> ·
  <a href="#use-it-from-a-terminal-a-coding-agent-or-a-browser">Local access</a> ·
  <a href="#vault-compatibility">Compatibility</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#development-stack">Build requirements</a> ·
  <a href="docs/security/threat-model.md">Threat model</a> ·
  <a href="SECURITY.md">Report a vulnerability</a> ·
  <a href="#contributing">Contribute</a>
</p>

OxideVault is an open-source credential manager written in [Rust](https://rust-lang.org/). Its [vault core](crates/oxidevault-core/) manages encrypted KDBX files independently of the user interface. The [GPUI](https://gpui.rs/) desktop app gives you access to passwords, one-time codes, notes and attachments. OxideVault works offline, requires no account or AI service and collects no analytics or telemetry.

The same vault can serve the tools you work with. A terminal command, a coding agent or a browser asks the desktop app for a credential, and you control approvals on the desktop. The tool never receives the vault file or the master password. This part is a [preview on Apple silicon](#use-it-from-a-terminal-a-coding-agent-or-a-browser).

[KeePass](https://keepass.info/) introduced the [KDBX vault format](https://keepass.info/help/kb/kdbx.html). You can open an existing vault in OxideVault and keep using the same file with KeePass, KeePassXC and other compatible apps. See [vault compatibility](#vault-compatibility) for format limits.

We use [AgenticFlowX](https://agenticflowx.github.io/) for spec-driven development, with [AI coding assistance](AI-DECLARATION.md) from [Anthropic’s Claude Code](https://claude.com/product/claude-code) and [OpenAI’s Codex](https://openai.com/codex/).

> [!IMPORTANT]
> OxideVault is in early development and has not undergone an independent security audit. Try the sample vault first and keep a separate backup before editing an existing vault.

![The Studio demo vault in OxideVault, with groups, entries and a selected login.](docs/assets/vault-view.png)

## Getting started

1. [Download the latest release](https://github.com/rixrix/oxidevault/releases/latest) and compare your download with its published SHA-256 checksum. On macOS, open the universal DMG or unzip the archive for your processor, depending on the release. Then move OxideVault to Applications.
2. Open the app and create a vault, or open an existing one. See [Open an existing KeePass vault](#open-an-existing-keepass-vault).
3. To explore first, download the [Studio sample vault](https://github.com/rixrix/oxidevault/raw/main/fixtures/kdbx/studio.kdbx) and unlock it with `@dminpw`. The password is public. Use Studio only for sample data.

Your operating system may block the first launch. See [First launch](#first-launch). Windows and Linux downloads are below.

### Open an existing KeePass vault

You can open a `.kdbx` file directly. No export or import is needed.

1. Keep a separate backup of your vault and retain any key file it requires.
2. Open a working copy in OxideVault with your usual credentials. Check the [format notes](#vault-compatibility) before saving.
3. To test compatibility, add a temporary entry to the copy, save it and close the vault. Reopen the copy in your usual KeePass app and check the entry and any fields or attachments you rely on.

<details>
<summary>See the unlock screen</summary>

![OxideVault unlock screen with a vault picker, master password field, and optional key file.](docs/assets/login-view.png)

</details>

### First launch

The [download page](docs/downloads.html) has copy buttons for commands that use the exact filename from each release. Verify the download against its `.sha256` file or `SHA256SUMS.txt` before opening it.

<details>
<summary>macOS · Open OxideVault for the first time</summary>

If macOS blocks the app after you try to open it, use **System Settings → Privacy & Security → Open Anyway**. You can also run the command for the folder that contains your verified copy. [Apple’s first-launch guidance](https://support.apple.com/en-us/102445)

If you moved the app to Applications, use Terminal to run:

```sh
xattr -dr com.apple.quarantine "/Applications/OxideVault.app" &&
  open "/Applications/OxideVault.app"
```

If you extracted the ZIP and left the app in Downloads, run:

```sh
xattr -dr com.apple.quarantine "$HOME/Downloads/OxideVault.app" &&
  open "$HOME/Downloads/OxideVault.app"
```

</details>

<details>
<summary>Windows · Run an installer or portable download</summary>

Run the setup file or extract the ZIP and run `oxidevault.exe`. If Windows blocks the verified download, paste the following into PowerShell. When prompted, paste the full path to the downloaded setup file or ZIP, then open the file normally. For the portable version, unblock the ZIP before extracting it. [Microsoft’s guidance on blocked downloads](https://support.microsoft.com/en-us/windows/security/information-about-the-attachment-manager-in-microsoft-windows)

```powershell
$file = (Read-Host 'Full path to the OxideVault setup file or portable ZIP').Trim('"')
Unblock-File -LiteralPath $file
```

</details>

<details>
<summary>Linux · Install a Debian package or run the portable archive</summary>

For a `.deb` download, paste this into a terminal and enter the full path when prompted.

```sh
printf 'Full path to the OxideVault .deb: '
IFS= read -r file
sudo apt install "$file"
```

For a portable tarball, paste this into a desktop terminal and enter the full path when prompted.

```sh
printf 'Full path to the OxideVault portable tarball: '
IFS= read -r file
cd "$HOME/Downloads" &&
  tar -xzf "$file" &&
  ./oxidevault-linux/oxidevault
```

</details>

### Windows and Linux downloads

<details>
<summary>Windows and Linux installers and portable archives</summary>

Recent Windows and Linux releases are experimental. When a release includes both options, choose the installer for a desktop shortcut or the portable archive to extract and run.

| Platform | Installer | Portable |
| --- | --- | --- |
| Windows x64 | Run `*-windows-x64-setup.exe` for a per-user installation with a Start menu shortcut. | Extract the `*-windows-x64-portable.zip` and run `oxidevault.exe`. |
| Linux x86-64 | Run `sudo apt install ./<filename>.deb` with the `*-linux-amd64.deb` file on a compatible Debian-based desktop. | Extract the `*-linux-x86_64-portable.tar.gz` and run `./oxidevault-linux/oxidevault`. |
| Linux ARM64 | Follow the same instructions with the `*-linux-arm64.deb` file. | Extract the `*-linux-aarch64-portable.tar.gz` and run `./oxidevault-linux/oxidevault`. |

Releases through v0.2.3 use an uppercase `OxideVault-v` filename prefix and `x86_64` for Windows. Releases through v0.2.2 omit `-portable`.

</details>

### Linux ARM64 and Raspberry Pi

<details>
<summary>Requirements and hardware status</summary>

Run OxideVault from a graphical desktop session. The app needs Wayland or X11 and a working Vulkan driver.

Raspberry Pi 4 and 5 with 64-bit Raspberry Pi OS Desktop (Trixie) are the initial hardware targets. The ARM64 build is configured in CI. Launching on physical Raspberry Pi hardware still needs verification. [Raspberry Pi OS downloads](https://www.raspberrypi.com/software/operating-systems/) · [Mesa Vulkan driver for Raspberry Pi](https://docs.mesa3d.org/drivers/v3d.html)

</details>

## Features

| Feature | What you can do |
| --- | --- |
| **Vaults** | Create and switch vaults, change credentials and tune key derivation. Unlock with a password, a key file or both. |
| **Entries** | Search by text, group or tag. Manage custom fields, attachments, history and deleted entries. |
| **Command palette** | Press ⌘K on macOS to find an entry or run a command. Search by title, user name, site, group or tag. |
| **Entry list and layout** | Use the arrow keys to select an entry and Enter to open its details. Resize the panes or collapse the tags section. The app remembers your layout. |
| **Credentials** | Open **File → Password Generator…** to generate a password or passphrase without editing an entry. View and copy time-based one-time passwords (TOTP) from entry details. |
| **Vault health** | Find weak or reused passwords and expired entries. Review affected entries and exclude individual entries from checks. |
| **Migration** | Preview imports from Bitwarden JSON, 1Password 1PUX, LastPass CSV, KeePassXC CSV or generic CSV. Export entries to plaintext CSV. |
| **Preferences** | Choose a light or dark theme or follow the system. Set auto-save, encrypted backups, idle lock and clipboard clearing in one place. |
| **Clipboard** | See how long a copy will remain on the clipboard (30 seconds by default). Choose **Clear now** to remove it early. |
| **Idle protection** | A clean vault locks after inactivity (5 minutes by default). If you have a draft or unsaved changes, the app hides the vault and keeps your work in memory. Unlock to resume without saving the draft to disk. |
| **Terminal and coding agents (preview)** | Bind vault fields to a project and environment. Approve one command on the desktop for a single run or a limited time. Review requests and stop approvals in Local Access. |
| **Browser extension (preview)** | Request a fill from the popup, a shortcut or the context menu. Check the site and fields on the desktop. Approve each step separately when a site asks for your user name and password on different pages. |

Both previews require an Apple silicon Mac and a development build. See [local access status](#status-of-local-access) for platform limits.

## Use it from a terminal, a coding agent or a browser

Local access lets other programs on your Mac use a credential from the unlocked vault without holding the vault or its master password. Pair each client with the desktop app. Firefox requires pairing again after a restart. The desktop asks you to approve each browser fill and each command that has no matching timed approval.

![A coding agent or terminal asks through the CLI and a browser asks through the extension. You allow or deny each request in the OxideVault desktop app. The vault stays with the app. An approved command gets its values for one run and an approved login is filled once.](docs/assets/local-access.svg)

For a terminal request, the paired client receives the raw values you approve. Other programs running under the same account can act as that client. Review the command and the files it runs before approving it.

![A run request in OxideVault: the program, its arguments, the project folder, the environment and which vault field each key receives, with Deny, Allow for… and Allow once.](docs/assets/local-access-request.png)

- **Command environment.** `oxidevault-cli run -- <command>` gives the command the approved values in its environment. The command and programs it starts can save or send them. CLI masking reduces accidental output. See the [agent walkthrough](fixtures/local-access/README.md#check-the-project-before-a-run) for its limits and how to stop background tasks.
- **Approval names what runs.** The card shows the program, its arguments, the project folder, the environment and which vault field each key receives. A change to any of them asks again.
- **Timed approval for long runs.** **Allow for…** approves that exact command for 15 minutes to 12 hours, so a coding agent can repeat it without a prompt each time. You can let it keep working after the vault locks. It then holds only the values of its own keys, and **Stop all** on the lock screen ends timed approvals without a password. Already running commands keep their values.
- **One vault, many projects.** Each project folder declares the keys it needs in a `.env.oxidevault` file, with one file per environment. You bind each key to a vault field once, and a binding never applies outside its folder and environment.
- **Browser fill.** Use the popup, a shortcut or the page context menu to request a fill. Choose a login and check the fields on the desktop. A separate user name or password step needs its own approval.
- **A record of every request.** Pairings, approvals, denials and each use of a timed approval are listed under **Activity**.

### How a request works

In a development build, use `oxidevault-cli --help` for terminal commands. The desktop executable accepts `--help`, `-h` or `help` as its first argument and exits without opening a window. To open a file with one of those names, include its directory, for example `./help`.

1. **Pair.** Run `oxidevault-cli setup` in a project folder, or choose **Pair with desktop** in the extension. Compare the code on both sides and allow the pair on the desktop.
2. **Bind.** In **File → Local Access…**, open the project and bind each key in its template to an entry field.
3. **Request.** Run the command through `oxidevault-cli run`, or choose **Fill this login** in the extension.
4. **Approve.** Allow once, allow for a time, or deny. The terminal and the popup say what happened and what to do next.

`oxidevault-cli status` shows whether the terminal is paired and which keys are ready, and `oxidevault-cli projects` lists the projects bound in the vault. Neither prints a value.

On macOS, run `oxidevault-cli watch` in a second terminal with the same client label and profile. Use **1–4** to see the overview, project readiness, timed approvals and recent activity for that pairing. Use **/** to filter and **q** to exit. The display refreshes about once a second. Only the desktop can approve a request. A lock or privacy cover hides the rows. Keep the companion `oxidevault-tui` beside the CLI.

For scripts, use `oxidevault-cli status --json`. To print a completion script, run `oxidevault-cli completions zsh`, replacing `zsh` with `bash` or `fish` as needed.

To try it in a project folder:

```bash
# Pair this terminal with the desktop app and list the keys to bind.
oxidevault-cli setup

# Check that the terminal is paired and which keys are ready.
oxidevault-cli status

# Run a command with the approved values in its environment.
oxidevault-cli run -- <your command>
```

The template file is `.env.oxidevault`. A line holds either a literal value or a `{{alias}}` that you bind to a vault field on the desktop. The synthetic project uses this shape:

```text
APP_MODE=local
DEMO_USER={{demo_user}}
```

Follow the [terminal walkthrough](fixtures/local-access/README.md) with the included synthetic project, or the [browser setup](extensions/browser/README.md) with a disposable browser profile.

### Status of local access

| Area | Status |
| --- | --- |
| macOS on Apple silicon, development build | Preview. Automated pairing and fill checks passed on Chromium 151 and 156 and Firefox 153.0.4 and 162.0. |
| Timed approval, several projects and the rebuilt screens | Merged. An attended run covered the desktop, the terminal and both browsers. The Dock badge, the notification and stable-browser toolbar clicks still need an attended check. |
| Browser shortcuts and context menus | Automated checks passed. Physical shortcuts and menu clicks still need an attended check in both browsers. |
| Production builds | The local broker stays disabled during qualification. |
| macOS on Intel, Windows and Linux | Not available. |
| Safari | Not available. |

## Vault compatibility

| Format   | Support                                                  |
| -------- | -------------------------------------------------------- |
| KDBX 4.1 | Read and write.                                          |
| KDBX 4.0 | Read. Saving writes KDBX 4.1, with notice in the app.    |
| KDBX 3.x | Read-only, with an explicit upgrade to KDBX 4 available. |

The [interoperability tests](docs/agents/testing.md#interoperability-evidence) exercise edits in both directions with KeePassXC, including attachments, history and key files.

<details>
<summary>Why did my vault open read-only?</summary>

Older KDBX files need an explicit upgrade before editing. A newer vault can also open read-only if OxideVault detects data it cannot preserve. Keep the original and use a copy when testing an upgrade.

</details>

<details>
<summary>Can I edit the same vault on multiple devices?</summary>

Use one writer at a time. If you sync the file yourself, close the vault and let the sync finish before opening it elsewhere. When OxideVault detects that the file changed during editing, choose **Save edits as a copy…** and pick a fresh filename. The copy holds your edits and the original holds the other writer’s changes. If you changed the master password or key file in this session, use the new credentials to open the copy. Choose **Reopen original** to unlock the version on disk.

</details>

<details>
<summary>What is the .old.kdbx file beside my vault?</summary>

Backups are enabled by default. Saving `work.kdbx` keeps the previous encrypted file as `work.old.kdbx`. The next save can replace that backup. To inspect it, copy it to a new name and open the copy with the credentials in use when that version was saved.

</details>

## Architecture

![The desktop app uses the Rust core to read and write a local KDBX vault and keep an optional encrypted backup. A browser extension and a CLI for terminals and coding agents are in preview and reach the vault only through the desktop app. A mobile app is under consideration.](docs/assets/architecture.svg)

The [desktop app](crates/oxidevault-app/) calls [`VaultService`](crates/oxidevault-core/src/service.rs) in the same process. The [Rust core](crates/oxidevault-core/) holds the unlocked vault in memory. The app manages windows, clipboard access and idle locking.

The [browser extension](extensions/browser/) and the [command-line interface](crates/oxidevault-cli/) are in preview. Neither opens the vault. Each asks the desktop app over a local socket that only your user account can reach, and the app releases a value only after you approve the request. The extension talks to the app through a small [native messaging host](crates/oxidevault-native-host/). See [local access](#use-it-from-a-terminal-a-coding-agent-or-a-browser) for what a request can and cannot do. The separate [command-line test driver](crates/oxidevault-core/examples/ov.rs) is for interoperability tests with KeePassXC.

We are also exploring a mobile app for vault access on the go.

### Roadmap

Delivery phases live in the [product blueprint](docs/specs/00-blueprint/blueprint.md). Current work is in [GitHub Issues](https://github.com/rixrix/oxidevault/issues) and [Projects](https://github.com/rixrix/oxidevault/projects).

### Saving an existing vault

When you open a vault, the [preservation check](crates/oxidevault-core/src/guard.rs) tests whether its data survives an in-memory round trip. If the data differs, the vault opens read-only.

```mermaid
flowchart TD
    Check{"File changed on disk?"}
    Check -->|Yes| Stop("Stop and report the conflict")
    Check -->|No| Write("Write and verify an encrypted temporary file")
    Write --> Backup("Back up the original if enabled")
    Backup --> Replace("Replace the vault file")

    classDef check fill:#43291f,stroke:#e58a5c,color:#fff
    classDef step fill:#222b35,stroke:#899bad,color:#fff
    classDef saved fill:#173430,stroke:#67d6bb,color:#fff
    classDef conflict fill:#48272b,stroke:#ef9696,color:#fff
    class Check check
    class Write,Backup step
    class Replace saved
    class Stop conflict
```

The [save routine](crates/oxidevault-core/src/save.rs) reads the temporary file back and compares its bytes with the encrypted data in memory. If verification or backup fails, the original stays in place. Another process can still write between the change check and replacement, so edit the vault in one app at a time.

## Privacy and security

- **Storage.** Vaults stay in the location you choose. Other software can copy files from a synced folder.
- **Key changes.** Changing the master password leaves existing backups encrypted with their previous credentials.
- **Exposure.** An unlocked vault holds decrypted data in memory. Clipboard managers can retain copied values. CSV exports contain plaintext.
- **Local access.** A program running as your own user account is outside the protection. A command you approve can print or send what it receives. A timed approval covers one exact command, not the files that command reads, so review what the command runs before you allow it for a time.

Read the [threat model](docs/security/threat-model.md) for platform limits and the [security policy](SECURITY.md) for supported releases and private reporting.

## Development stack

Use stable Rust and Cargo to build from source. The workspace declares a minimum Rust version of 1.89. See [Cargo.lock](Cargo.lock) for the exact dependency versions. If you download a release, you can skip the development tools.

| Purpose | Tools and libraries |
| --- | --- |
| Application | [Rust](https://rust-lang.org/), [GPUI](https://gpui.rs/) and [GPUI Component](https://crates.io/crates/gpui-component) |
| Workspace crates | [`oxidevault-core`](crates/oxidevault-core/) owns vault operations. [`oxidevault-app`](crates/oxidevault-app/) is the GPUI desktop app. [`oxidevault-access`](crates/oxidevault-access/) holds the headless project template and local access contracts. [`oxidevault-cli`](crates/oxidevault-cli/) is the terminal client for local project configuration. [`oxidevault-tui`](crates/oxidevault-tui/) provides the read-only terminal view. [`oxidevault-native-host`](crates/oxidevault-native-host/) is the native messaging bridge for the browser extension. |
| Browser extension | TypeScript built with [WXT](https://wxt.dev/) 0.21.5, TypeScript 7.0.2 and Vite 8.4.2, pinned in its [`package.json`](extensions/browser/package.json). It needs Node 22.12 or later. |
| Vault files | [keepass](https://github.com/sseemayer/keepass-rs) for KDBX parsing and encryption. See the [workspace manifest](Cargo.toml) for dependencies. |
| Native build | Xcode Command Line Tools on macOS, MSVC build tools and Windows SDK on Windows, or the [Linux build packages](.github/workflows/platform-builds.yml). Linux desktops need X11 or Wayland and Vulkan. |
| Contributor checks | rustfmt, Clippy, [rust-script](https://rust-script.org/), [ShellCheck](https://www.shellcheck.net/) and [rumdl](https://github.com/rvben/rumdl). |
| KeePassXC tests | Bash, Python and `keepassxc-cli` |
| Extension tests | Node, plus Playwright and OpenSSL for the Chromium smoke test. Firefox 153 or later for the Firefox tests. |

### Build from source

Run these commands in a POSIX shell to build the app and open a disposable copy of Studio. The sample password is `@dminpw`.

```sh
git clone https://github.com/rixrix/oxidevault.git
cd oxidevault
demo_dir="$(mktemp -d)" || exit 1
cp fixtures/kdbx/studio.kdbx "$demo_dir/studio.kdbx"
cargo run --locked -p oxidevault-app -- "$demo_dir/studio.kdbx"
```

Run `cargo run --locked -p oxidevault-app` without a file argument to open the vault picker.

To build the browser extension, install Node 22.12 or later and follow the [extension build steps](extensions/browser/README.md#build).

## Testing

```sh
scripts/check.rs --quick    # Format and lint checks
scripts/check.rs            # Also build API docs and run workspace tests
scripts/check.rs --interop  # Also test round trips with KeePassXC
```

`scripts/check.rs` also installs the browser extension from its lockfile, builds both targets twice, compares the builds byte for byte and runs the extension unit tests. It needs Node 22.12 or later. `scripts/check.rs --extension-only` runs only that part, and `--quick` skips it.

These tests need more than the default run. Their setup is in the [extension guide](extensions/browser/README.md#verification).

- **Extension unit tests.** Run `node --test tests/extension.test.mjs` from `extensions/browser` after a build.
- **Chromium smoke test.** Run `node tests/browser-smoke.mjs` from `extensions/browser`. It needs Playwright, its Chromium browser and OpenSSL. Set `PLAYWRIGHT_MODULE` if Playwright is outside the project's Node resolution path.
- **Firefox smoke test.** Run `node tests/firefox-smoke.mjs` from `extensions/browser`. It needs Firefox 153 or later and exits with status 77 and `NOT RUN` when it finds none. Set `FIREFOX_EXECUTABLE` to choose the binary.
- **Desktop and browser end-to-end tests.** `browser_e2e` is ignored by default. Build the native host and the terminal command, then run `cargo test --locked -p oxidevault-app --test browser_e2e -- --ignored`. It needs Playwright with the same module path setting, OpenSSL, the built extension and Firefox 153 or later for the Firefox test. It applies to macOS on Apple silicon.
- **Attended run.** `fixtures/local-access/attended.sh` wraps the [local access walkthrough](fixtures/local-access/README.md). You answer every desktop card yourself. It does not replace the automated suites.

The [quality workflow](https://github.com/rixrix/oxidevault/actions/workflows/platform-builds.yml) runs Rust checks, headless UI tests and native installer checks. KeePassXC round trips run in the local pre-push hook and on manual CI runs. The [vault core coverage report](docs/agents/testing.md#vault-core-line-coverage) gives the measured percentage, revision and scope. For individual CI results, open a [coverage run](https://github.com/rixrix/oxidevault/actions/workflows/coverage.yml) and read the job summary.

## Contributing

Found a bug or have an idea? Ask your coding agent to search [GitHub Issues](https://github.com/rixrix/oxidevault/issues) for a match. Have it add details to an existing issue or [open a new one](https://github.com/rixrix/oxidevault/issues/new) after you review the report.

- **For a bug**, include your OxideVault version, operating system and architecture, steps to reproduce with a synthetic vault, what you expected and what happened. Mention how often it happens.
- **For a feature request**, describe what you want to do, what gets in the way and how the change would help.

Keep real vaults, passwords, key files, exports and raw logs out of the agent conversation and the report. For suspected vulnerabilities, follow the [security policy](SECURITY.md) before sharing any details.

**We accept pull requests only from collaborators with write access to this repository.** Every pull request must link a GitHub issue, even for a small fix. Anyone can fork, modify and share OxideVault under the [MIT licence](LICENSE).

Start with the [contributor guide](CONTRIBUTING.md) for Git hooks, checks and VS Code debugging. The [blueprint](docs/specs/00-blueprint/blueprint.md) describes the architecture. See the [changelog](CHANGELOG.md) for shipped changes.

Browse the [feature specifications and designs](docs/specs/README.md) for current behaviour, platform limits and links to source and tests. The [published sprint records](docs/specs/900-sprint/) preserve earlier decisions.

## Acknowledgements

Thanks to Dominik Reichl and [KeePass](https://keepass.info) for the KDBX format, and to the [KeePassXC](https://keepassxc.org) contributors for their open-source work, which serves as a reference for interoperability.

## Licence

OxideVault is licensed under the [MIT Licence](LICENSE). Third-party components retain their own licences. See the [third-party notices](THIRD_PARTY_NOTICES.txt), including the [Phosphor](https://phosphoricons.com) and Lucide icon licences.
