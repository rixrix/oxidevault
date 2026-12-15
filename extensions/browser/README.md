# OxideVault browser extension

This development extension pairs one browser profile with OxideVault and requests an attended login fill. It is written in TypeScript and built with WXT from one source tree, with no interface framework. The build produces a Chromium Manifest V3 extension and a Firefox Manifest V3 extension for Firefox 153 or later.

| Target | Output folder | Identifier |
| --- | --- | --- |
| Chromium | `.output/chrome-mv3` | `bnalilkmbijhjcklmbgpdcbaldnjdfna`, from the pinned manifest key |
| Firefox | `.output/firefox-mv3` | `browser@oxidevault.dev` |

The native host name is `dev.oxidevault.browser`. Built output and `node_modules` are not committed.

## Build

Use Node 22.12 or later. Dependencies are pinned to exact versions and installed from the lockfile with lifecycle scripts disabled. Run these from `extensions/browser`.

```sh
npm ci --ignore-scripts
npx wxt prepare
npx tsc --noEmit
npm run build
```

`npm run build:chromium` and `npm run build:firefox` build one target.

## Load and pair

Register the native host first: in OxideVault, open **File → Local Access…** in the menu bar (or **Vault → Local access…** in the window), then the **Browsers** tab, and choose **Register** for the browser.

- **Chrome, Chromium or Edge.** Open the Extensions page, enable **Developer mode**, choose **Load unpacked** and select `.output/chrome-mv3`.
- **Firefox.** Open `about:debugging#/runtime/this-firefox`, choose **Load Temporary Add-on…** and select `.output/firefox-mv3/manifest.json`. A temporary add-on lasts until Firefox quits.

Select **Pair browser** in the desktop and **Pair with desktop** in the toolbar popup. Compare the codes in both windows before confirming. A missing host produces a connection status in the popup. Forgetting the pairing clears the profile's credential. Revoke the client on the desktop to invalidate it there.

On a top-level HTTPS login page, select **Fill this login**, use **Alt+Shift+F** or choose **Fill this login with OxideVault** from the browser context menu. **Alt+Shift+O** opens the popup. The options page shows the shortcuts assigned by your browser and help for each outcome.

Check the site and requested fields on the desktop before approving. A two-step login requires two approvals. The extension can also fill one unambiguous set of fields outside a form. In this case the desktop warns that the page handles the login through scripts. The toolbar badge shows progress, success or a problem. The extension keeps only a status word for a shortcut or menu result in session storage until the popup displays it.

Changing the page, form action or input elements cancels the pending fill. The page and its scripts can read a filled credential. An interrupted acknowledgement leaves the outcome uncertain. OxideVault never submits the form.

The popup shows one named state at a time, each with a heading, an explanation, one primary action and a hint: **Not paired**, **Compare the code**, **Paired**, **Ready to fill**, **Waiting for approval**, **Filling the login**, **Filled**, and a state for each failure, such as **No login form on this page**, **This page is not HTTPS**, **Denied**, **Expired**, **Not connected** and **Local access is paused**. Closing the popup does not cancel a request: it stays open in the desktop until answered or expired, and **Cancel** in the popup ends it. The header carries the OxideVault logo. `node scripts/make-icons.mjs` regenerates the 16, 32, 48 and 128 pixel toolbar icons from the desktop's icon source on macOS. The PNGs are committed and the build only copies them.

For a disposable test browser, run `node fixtures/local-access/browser-demo.mjs` from the repository root with `OXIDEVAULT_ACCESS_DIR` set. It starts the synthetic login page and opens a Chromium-family browser from `/Applications`, or the one named in `OXIDEVAULT_BROWSER`, on it with `.output/chrome-mv3` loaded in a fresh profile. If the browser ignores the load request, it prints the **Load unpacked** steps. `--dry-run` prints the command without opening a browser.

The [local access walkthrough](../../fixtures/local-access/README.md) covers both browsers step by step with a synthetic login page.

## Differences between the targets

- **Background.** Chromium runs a service worker. Firefox runs an event page.
- **Pair credential.** Chromium keeps it in local extension storage limited to trusted contexts. Firefox cannot limit local storage that way, so the Firefox build keeps the credential in session storage. It is held in memory and a Firefox restart needs a new pairing.
- **Manifest.** The Firefox manifest has a fixed Gecko identifier, a data-collection declaration of none and no manifest key.
- **Fill target.** A browser that cannot limit a fill to one document is refused before any request reaches the desktop.

## Verification

The unit tests run against the built output of each target. Run them from `extensions/browser` after a build.

```sh
node --test tests/extension.test.mjs
```

From the repository root, `scripts/check.rs --extension-only` installs from the lockfile with scripts disabled, runs the preparation step, checks types, builds each target twice and compares the two builds byte for byte. It fails on a remote URL or a development client in the output, then runs the unit tests.

The Chromium smoke test needs Playwright, its Chromium browser and OpenSSL. Set `PLAYWRIGHT_MODULE` to the installed module path if it is outside the project's Node resolution path. Set `CHROMIUM_EXECUTABLE` to use an existing Chrome for Testing binary.

```sh
node tests/browser-smoke.mjs
```

It loads the built Chromium output in a disposable profile, opens a loopback HTTPS form and registers a synthetic native helper. It asks the Chromium DevTools Protocol to activate the toolbar action on the fixture tab, which exercises the browser's `activeTab` grant. One scenario adds controls named `action` and `elements` to the form to check that the fill reads the form's own properties.

The Firefox harness drives an installed Firefox 153 or later with the built Firefox output as a temporary add-on. Set `FIREFOX_EXECUTABLE` to choose the binary. It exits with status 77 and prints `NOT RUN` when no Firefox is found.

```sh
node tests/firefox-smoke.mjs
```

For combined macOS qualification, build both extension targets, the native helper and the terminal command. Install Firefox 153 or later and run the GPUI browser integration test with the same Playwright environment. Set `OXIDEVAULT_TEST_NODE` for a particular Node executable and `OXIDEVAULT_NATIVE_HOST` for an alternate build location.

```sh
cargo build --locked -p oxidevault-native-host -p oxidevault-cli
cargo test --locked -p oxidevault-app --test browser_e2e -- --ignored
```

This test opens a synthetic KDBX vault in a GPUI test window, compares the desktop and browser pairing codes in memory, selects the matching login and clicks the desktop approval controls. It checks receipt in the original HTTPS document, repeats the operation across a same-origin reload during consent, and verifies the replacement form is empty and the vault bytes remain unchanged. It also terminates the extension worker between requests and verifies that the restarted worker can use the existing pairing.

The same command runs the leak matrix for Chromium. It fills, denies and navigates away with per-run synthetic markers, then searches the page and extension consoles, the page text and URL, extension storage, the native helper and paired terminal diagnostics, and the desktop's local access files for each marker in raw, URL-encoded and Base64 form. Each collector checks raw, URL-encoded and Base64 controls. The popup and background must each emit their own console marker. Two terminal status calls prove a live binding and a missing alias through the paired desktop and verify both CLI output streams. The result table names scenarios and surfaces and never a marker. Append `chromium_leak` to run only that test.

The Firefox matrix runs the same scenarios through `tests/firefox-leak.mjs`. It watches the fixture page through WebDriver BiDi and the extension through Firefox’s local add-on debugger. Each popup and background console control must appear in its own document, and the scan also covers messages from closed or unidentified extension documents. It reports `NOT RUN` with status 77 when Firefox 153+ is unavailable or the desktop test is absent from the selected Cargo target. A pass requires the named integration test to run successfully. The explicit Cargo qualification test fails if Firefox is missing.

To exercise the packaged CLI, native host and extension resources together, set `OXIDEVAULT_TEST_BUNDLE` to the absolute path of the development `.app` before running the browser integration tests. The broker runs inside the GPUI test process. The separate attended walkthrough covers the running desktop application.

Installed-host qualification requires a real toolbar click in Chrome stable and in Firefox stable, with consent in the desktop.

A manual run of **Quality and platform checks** compares both extension bundles byte for byte between macOS x64 and Linux ARM64 at the same commit. The macOS job also compares its two local builds.
