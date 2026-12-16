# Local access on macOS

This package includes the desktop app, the terminal command and the browser extension. Connected terminal and browser workflows are currently in development qualification on Apple silicon. Keep the app in a stable location before pairing a terminal or registering the browser. For a portable copy, substitute its absolute path for `/Applications/OxideVault.app` in the commands below.

## Terminal

In Terminal, run `command -v oxidevault-cli`. If it prints nothing, use the following in that window. This changes only the current shell and its children.

```sh
export PATH="/Applications/OxideVault.app/Contents/MacOS:$PATH"
oxidevault-cli --help
```

You can also run the packaged CLI directly.

```sh
"/Applications/OxideVault.app/Contents/MacOS/oxidevault-cli" --help
```

To keep a terminal command in your user bin directory, run the following once. The link command preserves an existing file at that name.

```sh
mkdir -p "$HOME/.local/bin"
ln -s "/Applications/OxideVault.app/Contents/MacOS/oxidevault-cli" "$HOME/.local/bin/oxidevault-cli"
```

If your shell does not already search that directory, add `export PATH="$HOME/.local/bin:$PATH"` to your shell profile.

In a project containing `.env.oxidevault`, unlock the vault, enable **Local access**, choose **Pair terminal** for a new terminal, then run `oxidevault-cli setup` in the project folder. It pairs the terminal if needed, asks the desktop to show the project and reports each alias as you bind it. Compare the pairing codes in both places. `oxidevault-cli status` reports what is ready, and `oxidevault-cli check --offline` checks the template without the desktop. Add `--env <name>` to use `.env.oxidevault.<name>`. `oxidevault-cli status --all` reports every environment of the folder, and `oxidevault-cli projects` lists the projects bound in the open vault. Set `OXIDEVAULT_CLIENT=<label>` to pair a terminal under its own label, so coding sessions do not wait on each other. **Allow for…** on a run request approves that exact command for 5 minutes to 12 hours without asking again, and **Keep working after the vault locks** lets it continue while the vault is locked. **Stop** and **Stop all** end timed approvals, and the lock screen offers **Stop all** without a password.

For a separate pairing, choose **Pair another terminal** or open **Clients** and choose **Pair terminal**. The same Terminal window works. Use an unused label and repeat it on later commands for that pairing. For example, run `OXIDEVAULT_CLIENT=terminal2 oxidevault-cli pair`, compare codes and approve in the desktop, then run `OXIDEVAULT_CLIENT=terminal2 oxidevault-cli status`. Omitting the prefix uses the shell’s existing selection, which defaults to the original pairing.

Run `oxidevault-cli watch` in a second terminal with the same label to follow that pairing’s project readiness, pending launch, timed approvals and recent activity. Keep the bundled `oxidevault-tui` beside the CLI. Press **1–4** to switch views or **q** to quit. Press **/** to filter and **Esc** to clear the filter. Only the desktop can approve requests. The screen clears its rows when the vault locks or is covered.

A command started by `run` receives a fixed `PATH` of `/usr/bin:/bin:/usr/sbin:/sbin`, your `HOME`, `TMPDIR`, `TERM`, `LANG`, `LC_ALL` and `LC_CTYPE`, and the template's keys. A tool that starts helpers from another folder needs a wrapper script that names them by full path. Each paired client can have one request waiting for approval, including a request to add a project. Another request requiring approval from the same client is answered `busy` until the first is answered.

## Browsers

The package holds a Chromium build of the extension in `Contents/Resources/browser` and a Firefox build in `Contents/Resources/browser-firefox`.

1. Open the desktop and enable **Local access** for the vault. Open the **Browser** tab and choose **Register** for your browser.
2. Load the extension.
   - **Chrome, Chromium or Edge.** Open the Extensions page, enable **Developer mode** and choose **Load unpacked**. Press **Command-Shift-G** in the chooser and enter `/Applications/OxideVault.app/Contents/Resources/browser`.
   - **Firefox 153 or later.** Open `about:debugging#/runtime/this-firefox`, choose **Load Temporary Add-on…** and select `/Applications/OxideVault.app/Contents/Resources/browser-firefox/manifest.json`. The add-on and its pairing last until Firefox quits.
3. Choose **Pair browser** in the desktop. Open the extension, start pairing, and compare the codes. On a matching HTTPS login page, use the extension's **Fill this login** action.

After moving a portable app, choose **Repair** for the browser so the registration names the new location, and load the extension from that copy. Choose **Remove** on the **Browser** tab and revoke the client on the **Clients** tab when removing browser access.
