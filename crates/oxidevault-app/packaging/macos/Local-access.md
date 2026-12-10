# Local access on macOS

This package includes the desktop app, the terminal command and the Chromium extension. Connected terminal and browser workflows are currently in development qualification on Apple silicon. Keep the app in a stable location before pairing a terminal or registering the browser. For a portable copy, substitute its absolute path for `/Applications/OxideVault.app` in the commands below.

## Terminal

Run the packaged CLI directly.

```sh
"/Applications/OxideVault.app/Contents/MacOS/oxidevault-cli" --help
```

To keep a terminal command in your user bin directory, run the following once. The link command preserves an existing file at that name.

```sh
mkdir -p "$HOME/.local/bin"
ln -s "/Applications/OxideVault.app/Contents/MacOS/oxidevault-cli" "$HOME/.local/bin/oxidevault-cli"
```

If your shell does not already search that directory, add `export PATH="$HOME/.local/bin:$PATH"` to your shell profile. In a project containing `.env.oxidevault`, use `oxidevault-cli check --offline` to check the template. For a connected check, unlock the vault, enable **Local access**, choose **Pair terminal** and run `oxidevault-cli pair`. Compare the codes in both places.

## Google Chrome

1. Open the desktop and enable **Local access** for the vault. Choose **Register or repair Chrome host**.
2. Open Chrome's Extensions page, enable **Developer mode** and choose **Load unpacked**. Press **Command-Shift-G** in the chooser and enter `/Applications/OxideVault.app/Contents/Resources/browser`.
3. Choose **Pair browser** in the desktop. Open the extension, start pairing, and compare the codes. On a matching HTTPS login page, use the extension's **Fill** action.

After moving a portable app, repeat host registration for its new location and load the extension from that copy. Use **Remove Chrome registration** and revoke the pairing in the desktop when removing browser access.
