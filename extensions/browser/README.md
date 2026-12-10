# OxideVault browser extension

This development extension pairs one Chromium profile with OxideVault and requests an attended login fill. Load the extension directory with **Load unpacked** in Chromium’s Extensions page. The development ID is `bnalilkmbijhjcklmbgpdcbaldnjdfna`. The native host name is `dev.oxidevault.browser`.

Pairing requires a registered native host and a running desktop that implements browser enrollment. Select **Pair browser** in the desktop and **Pair with desktop** in the toolbar popup. Compare the codes in both windows before confirming. A missing host produces a connection status in the popup. Forgetting the pairing clears the profile’s credential. Revoke the enrollment on the desktop to invalidate it there.

On a top-level HTTPS login page, select **Fill this login**, then choose the entry in OxideVault. Changing the page, form action or input elements cancels the pending fill. The page and its scripts can read a filled credential. An interrupted acknowledgement leaves the outcome uncertain.

## Verification

Run the manifest and native-envelope tests with Node 22 or later from the repository root.

```sh
node --test extensions/browser/tests/extension.test.mjs
```

On macOS or Linux, the browser smoke test needs Playwright, its Chromium browser and OpenSSL. Set `PLAYWRIGHT_MODULE` to the installed module path if it is outside the project's Node resolution path. Set `CHROMIUM_EXECUTABLE` to use an existing Chrome for Testing binary.

```sh
node extensions/browser/tests/browser-smoke.mjs
```

The smoke test creates a disposable profile, opens a loopback HTTPS form, and registers a synthetic native helper. It uses the release manifest and asks the Chromium DevTools Protocol to activate the toolbar action on the fixture tab. This exercises the browser’s `activeTab` grant. Installed-host qualification requires a real toolbar click in Chrome stable and consent in the desktop.

For a combined macOS run, build the native helper, then run the GPUI browser integration test with the same Playwright and Chrome environment. Set `OXIDEVAULT_TEST_NODE` for a particular Node executable and `OXIDEVAULT_NATIVE_HOST` for an alternate build location.

```sh
cargo build --locked -p oxidevault-native-host
cargo test --locked -p oxidevault-app --test browser_e2e -- --ignored
```

This test opens a synthetic KDBX vault in a GPUI test window, compares the desktop and browser pairing codes in memory, selects the matching login and clicks the desktop approval controls. It checks receipt in the original HTTPS document, repeats the operation across a same-origin reload during consent, and verifies the replacement form is empty and the vault bytes remain unchanged. Browser activation requires a Chromium build supporting `Extensions.triggerAction`.

The same test terminates the extension worker between requests and verifies that the restarted worker can use the existing pairing. It inspects extension storage and the desktop journal for the synthetic login markers. A test client then receives an approved login through the native host and closes its connection before acknowledging receipt. The desktop must record that outcome as unknown.
