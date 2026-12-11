# Local access walkthrough

This walkthrough takes a clean build to an approved `run` in two environments, then to a browser fill. It uses the synthetic vault and this folder as the project. It applies to the Apple silicon development build. Use synthetic credentials throughout. The example command prints only the literal project mode.

Each step names the window it happens in:

- **Terminal A** runs the desktop.
- **Terminal B** is the project terminal.
- **Terminal C** starts the disposable browser instances.
- **Desktop** is the OxideVault window.
- **Chrome** and **Firefox** are the browsers.

The project declares three aliases in two template files: `.env.oxidevault` for the default environment and `.env.oxidevault.staging` for `staging`.

Requests from a terminal or browser do not count as activity in the desktop. With the default idle setting, five minutes without input in the desktop window suspends local access, and a command then answers `suspended` or `locked`. If that happens, return to the desktop, unlock if asked, choose **Resume local access** and repeat the step.

## Part 1: Prepare the test bundle and profile

1. **Terminal A.** Start at the repository root. If a review bundle was prepared for this revision, skip the build block. To build or refresh it yourself, use Node 22.12 or later, npm, and the contributor Rust toolchain.

   ```sh
   scripts/mac-bundle.rs dev target/sprint-09-review
   ```

2. **Terminal A.** Use the bundled desktop, CLI, native host and extensions together. Copy the synthetic vault to a unique working folder. The first output line sets the working folder for the other terminals. Keep the two absolute paths that follow for the browser file choosers.

   ```sh
   export OV="$PWD"
   export APP="$OV/target/sprint-09-review/OxideVault.app"
   export WALK="$(mktemp -d /private/tmp/ov-walkthrough.XXXXXX)"
   export OXIDEVAULT_ACCESS_DIR="$WALK/profile"
   mkdir "$WALK/home" "$WALK/firefox"
   cp fixtures/kdbx/interop-sample.kdbx "$WALK/vault.kdbx"
   printf 'export WALK=%s\n' "$WALK"
   printf 'Chrome folder: %s\nFirefox manifest: %s\n' \
     "$APP/Contents/Resources/browser" "$APP/Contents/Resources/browser-firefox/manifest.json"
   ```

3. **Terminal B.** Start at the repository root and paste the export command printed in Terminal A. Put the bundled CLI on this terminal's search path, then enter the synthetic project.

   ```sh
   export OV="$PWD"
   export APP="$OV/target/sprint-09-review/OxideVault.app"
   export PATH="$APP/Contents/MacOS:$PATH"
   export OXIDEVAULT_ACCESS_DIR="$WALK/profile"
   cd fixtures/local-access
   ```

## Part 2: Enable local access and set up the project

1. **Terminal A.** Start the desktop with the working copy of the vault.

   ```sh
   env HOME="$WALK/home" CFFIXED_USER_HOME="$WALK/home" "$APP/Contents/MacOS/OxideVault" "$WALK/vault.kdbx"
   ```

2. **Desktop.** Unlock with the fixture password `ov-fixture-password`. Open **Vault → Local access…**. The status reads **Off for this vault**.

3. **Desktop.** Choose **Enable local access**. A notice confirms it, the status reads **Enabled for this vault**, and a three-step guide appears with step 1 marked **Done**.

4. **Terminal B.** Check the template without contacting the desktop. It lists `demo_user`, `demo_value` and `mail_value` and reports the bindings as unchecked.

   ```sh
   oxidevault-cli check --offline
   ```

5. **Desktop.** In guide step 2, choose **Pair terminal**. A notice says the desktop is waiting for a terminal client. The pairing window stays open for two minutes.

6. **Terminal B.** Start the setup. It finds that the terminal is not paired and starts pairing.

   ```sh
   oxidevault-cli setup
   ```

7. **Terminal B and Desktop.** A pairing code now appears in the terminal and in the desktop. The desktop offers no copy action for it on purpose: it is compared by eye. If the codes match, type the code in the terminal and press Return.

8. **Desktop.** A request card appears above the tabs. **Allow once** stays unavailable for half a second after a card appears. Choose **Allow once**. A notice names the paired terminal.

9. **Desktop.** A second card asks **Add this project?** and shows this folder. The desktop has read nothing from the folder yet. Choose **Add**. The **Projects** tab opens the project with its three aliases, each with its environment key and the state **Not bound**.

10. **Desktop.** Bind the aliases. For each one, choose **Bind**, search for the entry, choose it, choose the field, keep **Run command** and choose **Save binding**. No alias is typed.

    | Alias | Entry | Field |
    | --- | --- | --- |
    | `demo_user` | Example Login | `UserName` |
    | `demo_value` | Example Login | `Password` |
    | `mail_value` | Mail Account | `Password` |

11. **Terminal B.** As each binding is saved, `setup` prints the alias as `ready`. After the third it prints `oxidevault-cli run -- /bin/pwd` and ends. The desktop offers the same command to copy. Approving it prints the project directory.

12. **Terminal B.** Ask for the status as text, then as one JSON object. Both report the desktop, local access, the vault, the pair and each alias. Neither contains a value.

    ```sh
    oxidevault-cli status
    oxidevault-cli status --json
    ```

## Part 3: Run a command

1. **Terminal B.** Request a run. The child prints the literal `APP_MODE`, so no bound value reaches the terminal. The terminal prints one waiting line.

   ```sh
   oxidevault-cli run -- /usr/bin/printenv APP_MODE
   ```

2. **Terminal B.** Keep this terminal in front when the pending request arrives. For one pending request, look for a Dock badge of **1** and a system notification. Terminal B should keep keyboard focus. If the system asks about notification permission, record the choice.

3. **Desktop.** Switch to the app. The card shows the program, arguments, project, exact template filename, and each released key with its entry title and field name. Choose **Allow once** and check that the Dock badge clears after the only pending request is answered.

4. **Terminal B.** The child prints `local`. Check the exit status.

   ```sh
   echo $?
   ```

   It prints `0`.

5. **Terminal B.** Repeat the `run` command from step 1.

6. **Desktop.** Choose **Deny** and check that the Dock badge clears again.

7. **Terminal B.** No child output appears. The message says the request was denied and names the next step. `echo $?` prints `4`.

## Part 4: A second environment

1. **Terminal B.** Set up the `staging` environment. It reads `.env.oxidevault.staging`.

   ```sh
   oxidevault-cli setup --env staging
   ```

2. **Desktop.** Choose **Add** on the card. It names the environment `staging`. The project appears as its own row, and its aliases are **Not bound**: the bindings from Part 2 do not apply here.

3. **Desktop.** Bind the three aliases again. Give `demo_value` a different entry this time.

   | Alias | Entry | Field |
   | --- | --- | --- |
   | `demo_user` | Example Login | `UserName` |
   | `demo_value` | Mail Account | `Password` |
   | `mail_value` | Mail Account | `Password` |

4. **Terminal B.** When `setup` ends, run in `staging`.

   ```sh
   oxidevault-cli run --env staging -- /usr/bin/printenv APP_MODE
   ```

5. **Desktop.** The card names the environment `staging`. The approval from Part 3 does not cover it. Choose **Allow once**.

6. **Terminal B.** The child prints `staging`.

7. **Desktop.** Open **Activity**. It lists the enable, the pair, each bind and each run with its environment and outcome. Use the filter to show one operation.

## Part 5: Revoke

1. **Desktop.** Open **Clients**. Choose **Revoke** on the terminal row.

2. **Desktop.** A confirmation names the client. Choose **Cancel** first: nothing changes. Choose **Revoke** again, then **Revoke client**. A notice confirms it.

3. **Terminal B.** Ask for the status again.

   ```sh
   oxidevault-cli status
   echo $?
   ```

   It reports that this terminal is no longer paired, names the next step and ends with status `3`.

4. **Desktop.** Open **Activity**. The revoke is recorded.

## Part 6: A second desktop is refused

1. **Terminal B.** With the first desktop still running and local access enabled, start a second desktop on the same vault copy and the same local access folder.

   ```sh
   env HOME="$WALK/home" CFFIXED_USER_HOME="$WALK/home" "$APP/Contents/MacOS/OxideVault" "$WALK/vault.kdbx"
   ```

2. **Second Desktop.** Unlock, open **Vault → Local access…** and choose **Enable local access**. A failure notice appears and the status stays **Off for this vault**. Only one desktop may write the local access state.

3. **Second Desktop.** Quit it. Press Control-C in Terminal B if the command is still attached.

## Part 7: Fill a login in Chrome

This part has four stages: add a login to the vault, connect a test Chrome to the desktop, pair them, then fill. It takes about ten minutes. Keep the desktop from Part 2 open throughout.

Where you are after Parts 5 and 6:

- **Desktop.** The first desktop window from Part 2 is still open, with local access enabled. This is the window to use. The second desktop from Part 6 has been quit.
- **Clients.** The terminal was revoked in Part 5, so the **Clients** tab is empty. That is expected. A browser pairs separately in Stage 3, and nothing in this part needs the terminal paired again.
- **Terminal B.** It is back at its prompt in `fixtures/local-access`. If the second desktop's command is still attached, press Control-C.

If you skipped Parts 5 and 6, this part works the same way; the **Clients** tab then still lists the terminal.

You need Google Chrome in Applications, and Node 22 or later with OpenSSL in Terminal B. If you use nvm, run `nvm use 22` in Terminal B first.

The test Chrome is a separate window with its own empty profile inside the working folder. Your normal Chrome, its profile and its extensions are not touched.

### Stage 1: A login page and a matching entry

1. **Terminal B.** Start the synthetic login page. This command keeps running; leave it.

   ```sh
   node "$OV/fixtures/local-access/login-page.mjs"
   ```

   It prints `Synthetic login page: https://127.0.0.1:8443/login`.

2. **Desktop.** If the window shows the local access screen, choose **Back to vault**. Unlock or choose **Resume local access** if asked.

3. **Desktop.** Create an entry with **New entry** (Command-N). Give it any title, a made-up user name and password, and this URL:

   ```text
   https://127.0.0.1:8443/login
   ```

   Save the entry, then save the vault with **Save**. The fill only offers entries whose URL matches the page, so the URL must be exact.

### Stage 2: Connect a test Chrome to the desktop

1. **Desktop.** Open **Vault → Local access…**, then the **Browser** tab. On the Chrome row choose **Register**. The row now reads **Registered**. This tells the test Chrome where to find the OxideVault helper.

2. **Terminal C.** Start at the repository root. Paste the `export WALK=...` line that Terminal A printed in Part 1, then start the test Chrome.

   ```sh
   export OXIDEVAULT_ACCESS_DIR="$WALK/profile"
   env HOME="$WALK/home" CFFIXED_USER_HOME="$WALK/home" \
     "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" \
     --user-data-dir="$WALK/home/Library/Application Support/Google/Chrome" &
   ```

   A new Chrome window opens with a first-run page and no bookmarks. That is the test Chrome. Use only this window for the rest of this part.

3. **Test Chrome.** Type `chrome://extensions` in the address bar. Turn on **Developer mode** at the top right, then choose **Load unpacked**.

4. **Test Chrome, file chooser.** Press Command-Shift-G, paste the **Chrome folder** path that Terminal A printed in Part 1, press Return, then choose **Select**. An **OxideVault** card appears on the extensions page.

5. **Test Chrome.** Click the puzzle-piece **Extensions** button in the toolbar and pin **OxideVault**, so its button stays visible.

### Stage 3: Pair the browser

Place the test Chrome and the desktop side by side. Both stay visible for the rest of this part: a browser can cancel a fill when its page is hidden.

1. **Desktop.** Choose **Pair browser**. It is in step 2 of the setup guide at the top of the local access screen. If a client is already listed, it is on the **Clients** tab instead. A notice says the desktop is waiting.

2. **Test Chrome.** Click the **OxideVault** toolbar button and choose **Pair with desktop**. A pairing code appears in the extension and in the desktop.

3. **Test Chrome.** If the two codes are the same, choose **Codes match**.

4. **Desktop.** A request card appears above the tabs. Choose **Allow once**. The **Clients** tab now lists the browser.

### Stage 4: Fill the login

1. **Test Chrome.** Open the login page:

   ```text
   https://127.0.0.1:8443/login
   ```

   Chrome warns that the connection is not private, because the page uses a certificate made for this run. Choose **Advanced**, then the link to proceed to `127.0.0.1`. A form with a user name and a password field appears.

2. **Test Chrome.** Click the **OxideVault** toolbar button and choose **Fill this login**.

3. **Desktop.** A card lists the entries whose URL matches the page. Choose the entry from Stage 1, then **Allow once**.

4. **Test Chrome.** The user name and password fields are now filled.

5. **Terminal B.** Check that it has not printed `The form was submitted.` The fill never submits the form.

If something does not happen:

| What you see | What to do |
| --- | --- |
| The Chrome row reads **Browser not found** | Chrome is not in Applications. Install it there or skip this part. |
| The extension says the desktop is unavailable | The test Chrome was not started from Terminal C with the command above, or **Register** was not chosen first. Quit the test Chrome, check Stage 2 step 1, and start it again. |
| No card appears in the desktop | Local access was suspended after five idle minutes. Choose **Resume local access** and repeat the step. |
| The card lists no entry | The entry's URL does not match the page exactly, or the vault was not saved. Repeat Stage 1 step 3. |

## Part 8: Fill a login in Firefox

Use Firefox stable, version 153 or later. The command below assumes Firefox is installed in Applications. For a temporary copy elsewhere, set `FIREFOX_EXECUTABLE` in Terminal C to the full path of `Firefox.app/Contents/MacOS/firefox` inside that copy. The temporary add-on and its pairing last until Firefox quits.

1. **Terminal C, then Desktop.** Start Firefox with its own profile and the same temporary home. In the desktop, open **Browser** and choose **Register** on the Firefox row.

   ```sh
   env HOME="$WALK/home" CFFIXED_USER_HOME="$WALK/home" \
     "${FIREFOX_EXECUTABLE:-/Applications/Firefox.app/Contents/MacOS/firefox}" \
     --no-remote --profile "$WALK/firefox" &
   ```

2. **Firefox.** Open `about:debugging#/runtime/this-firefox` and choose **Load Temporary Add-on…**. In the chooser press **Command-Shift-G**, paste the absolute **Firefox manifest** path printed in Part 1, press Return and open that file.

3. **Desktop.** Choose **Pair browser** on the **Clients** tab.

4. **Firefox.** Open the OxideVault extension and choose **Pair with desktop**. Compare the codes and choose **Codes match**.

5. **Desktop.** Choose **Allow once**.

6. **Firefox.** Open `https://127.0.0.1:8443/login` and accept the certificate warning for this page.

7. **Firefox.** Click the extension and choose **Fill this login**.

8. **Desktop.** Choose the entry, then **Allow once**.

9. **Firefox.** The fields are filled and the form is not submitted.

## Clean up

1. **Desktop.** On the **Clients** tab, revoke the browser clients created in this walkthrough. On the **Browser** tab, choose **Remove** for each registration you created. Choose **Turn off** and quit the desktop to return Terminal A to its shell.

2. **Terminal B.** Press Control-C to stop the login page.

3. **Chrome and Firefox.** Quit the disposable instances. Their extensions are removed with their profiles.

4. **Terminal A.** Remove the working folder.

   ```sh
   case "${WALK:-}" in
     /private/tmp/ov-walkthrough.??????) rm -r -- "$WALK" ;;
   esac
   ```

## Notes

- When recording an attended result, include the app build, macOS and browser versions, whether Terminal B kept focus, and any step where you needed help. Record labels and outcomes only. Keep pairing codes, field values and tokens out of the notes.
- When a command runs inside a coding tool's sandbox and reports `desktop unavailable`, the message prints the local access socket path. Allow that path in the tool's settings.
- A command started by `run` receives a minimal environment: a fixed `PATH` of `/usr/bin:/bin:/usr/sbin:/sbin`, the caller's `HOME`, `TMPDIR`, `TERM`, `LANG`, `LC_ALL` and `LC_CTYPE`, and the template's keys. The command itself is found with your own `PATH` before the request. A tool that starts helpers from another folder needs a wrapper script that names them by full path. A template cannot set `PATH` or another reserved key.
- Each paired client can have one request waiting for approval. A second request from the same client is answered `busy` until the first is answered.
- `oxidevault-cli --help` lists the commands. Each command has its own `--help` with one example.
