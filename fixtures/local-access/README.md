# Local access walkthrough

This walkthrough connects two projects and a browser to the synthetic vault, then tries single approvals, timed approvals, a timed approval that outlasts the vault lock, and a pause. It applies to the Apple silicon development build. Use synthetic data only. Every command prints at most a literal such as `local`, never a bound value.

Each step names its window:

- **Terminal A** runs the desktop.
- **Terminal B** is the first project's terminal, in this folder.
- **Terminal C** is a second terminal with its own client label, in the second project.
- **Desktop** is the OxideVault window.
- **Test browser** is the Chromium-family browser the helper opens.

Requests from a terminal or browser do not count as activity in the desktop. After five minutes without input there, the vault locks and local access suspends. Unlock, choose **Resume local access** if asked, and repeat the step.

The project has two template files, `.env.oxidevault` and `.env.oxidevault.staging`, each with the aliases `demo_user`, `demo_value` and `mail_value`.

## Part 1: Prepare

1. **Terminal A.** At the repository root, build the test bundle. Skip this if a review bundle exists for this revision. It needs Node 22.12 or later, npm and the contributor Rust toolchain.

   ```sh
   scripts/mac-bundle.rs dev target/sprint-09-review
   ```

2. **Terminal A.** Set up the working folder and start the desktop on a copy of the vault.

   ```sh
   export OV="$PWD"
   export APP="$OV/target/sprint-09-review/OxideVault.app"
   export W=/private/tmp/ov-walkthrough
   export OXIDEVAULT_ACCESS_DIR="$W/profile"
   mkdir -p "$W/home" "$W/second"
   cp fixtures/kdbx/interop-sample.kdbx "$W/vault.kdbx"
   env HOME="$W/home" CFFIXED_USER_HOME="$W/home" "$APP/Contents/MacOS/OxideVault" "$W/vault.kdbx"
   ```

3. **Terminal B.** At the repository root, put the bundled CLI on the search path and enter the project.

   ```sh
   export OV="$PWD"
   export APP="$OV/target/sprint-09-review/OxideVault.app"
   export OXIDEVAULT_ACCESS_DIR=/private/tmp/ov-walkthrough/profile
   export PATH="$APP/Contents/MacOS:$PATH"
   cd fixtures/local-access
   oxidevault-cli check --offline
   ```

   It lists the three aliases as not checked and contacts nothing.

## Part 2: First project

1. **Desktop.** Unlock with the fixture password `ov-fixture-password`. Open **File → Local Access…** in the menu bar, or **Vault → Local access…** in the window, and choose **Enable local access**. The setup guide shows a **Terminal** track with five steps: Turn on, Pair a terminal, Add a project, Bind an alias, Try it. Step 1 reads **Done**.

2. **Desktop.** Choose **Pair terminal**. The pairing window stays open for two minutes.

3. **Terminal B.** Run `oxidevault-cli setup`. It pairs this terminal and prints a code.

4. **Terminal B and Desktop.** Compare the codes by eye, then type the code in the terminal. The desktop has no copy action for it on purpose.

5. **Desktop.** A card appears in **Waiting for you**. **Allow once** is unavailable for half a second. Choose it. Then choose **Add** on **Add this project?**.

6. **Desktop.** Open the project on the **Projects** tab and bind each alias with **Bind**: pick the entry, then the field, keep **Run command**, and choose **Save binding**.

   | Alias | Entry | Field |
   | --- | --- | --- |
   | `demo_user` | Example Login | `UserName` |
   | `demo_value` | Example Login | `Password` |
   | `mail_value` | Mail Account | `Password` |

7. **Terminal B.** `setup` reports each alias as `ready` and ends with a `run` line. Check the result:

   ```sh
   oxidevault-cli status
   ```

## Part 3: A second project and a labelled terminal

1. **Terminal C.** Start at the repository root in a new terminal. Make a second project with one alias.

   ```sh
   export OV="$PWD"
   export APP="$OV/target/sprint-09-review/OxideVault.app"
   export OXIDEVAULT_ACCESS_DIR=/private/tmp/ov-walkthrough/profile
   export PATH="$APP/Contents/MacOS:$PATH"
   export OXIDEVAULT_CLIENT=second
   printf 'APP_MODE=second\nDEMO_USER={{demo_user}}\n' > /private/tmp/ov-walkthrough/second/.env.oxidevault
   cd /private/tmp/ov-walkthrough/second
   ```

2. **Desktop.** Choose **Pair terminal**. **Terminal C.** Run `oxidevault-cli pair`. Compare the codes and type the code. **Desktop.** Choose **Allow once**. The **Clients** tab now lists a **Client label** of `second`. A label keeps its own token file, so this terminal waits on its own request and does not queue behind Terminal B.

3. **Desktop.** On the **Projects** tab choose **Add project folder…**, pick `/private/tmp/ov-walkthrough/second`, and choose **Add** on **Add this folder?**. Nothing in the folder is read before that.

4. **Desktop.** Open the new project and bind `demo_user` to Example Login, `UserName`.

5. **Terminal C.** Look at the projects and states. Both commands print names and states only.

   ```sh
   oxidevault-cli status
   oxidevault-cli projects
   ```

6. **Terminal B.** `projects` lists both folders. `status --all` reports the default and `staging` environments of this project. `staging` has no bindings yet.

   ```sh
   oxidevault-cli projects
   oxidevault-cli status --all
   ```

## Part 4: An approved run

1. **Terminal B.** Request a run. It prints a waiting line and holds.

   ```sh
   oxidevault-cli run -- /usr/bin/printenv APP_MODE
   ```

2. **Desktop.** The card shows the program, arguments, project, template file and each key with its entry and field. With the bundle you also see a Dock badge of 1 and a system notification. Choose **Allow once**.

3. **Terminal B.** It prints `Approved. Running /usr/bin/printenv`, then `local`. `echo $?` prints `0`.

4. **Terminal B.** Run it again. **Desktop.** Choose **Deny**. The command prints no output and `echo $?` prints `4`.

## Part 5: Allow for a time

1. **Terminal B.** Run the command again.

2. **Desktop.** Choose **Allow for…**. Nothing is chosen for you. Choose **15 minutes**. A warning says the approval ends at the vault lock after five minutes without input, unless the box is ticked. Leave the box empty and choose **Allow for 15 minutes**.

3. **Terminal B.** It prints `Covered by a grant until` a clock time `(use 1 of 100)` and the output. The grant appears in **Active grants** with its end time and use count.

4. **Terminal B.** Run the same command a few more times. There is no prompt, and the use count rises.

5. **Terminal B.** Change one argument. The request asks again.

   ```sh
   oxidevault-cli run -- /usr/bin/printenv APP_MODE DEMO_USER
   ```

   **Desktop.** Choose **Deny**.

6. **Terminal B.** Run `/usr/bin/printenv APP_MODE` once more. **Desktop.** Choose **Allow for…**, then **Custom…**, enter `20`, choose **minutes** and choose **Allow for 20 minutes**. Try `3` minutes and `13` hours first: the card names the range, 5 minutes to 12 hours, and keeps the button off.

7. **Desktop.** Choose **Stop** on one grant row. The next request asks again.

## Part 6: Keep working after the vault locks

1. **Terminal B.** Run the command. **Desktop.** Choose **Allow for…**, **4 hours**, tick **Keep working after the vault locks**, and read the note that names the keys that stay available and what stays in memory. Choose **Allow for 4 hours**. The grant row reads **Keeps working after lock**.

2. **Desktop.** Lock with Command-L. The lock screen says one timed approval is still working and offers **Stop all**. It shows no command, path or key name.

3. **Terminal B.** The same command still runs, with no prompt. Then change an argument. The command ends with `locked` and status `3`, with no prompt.

   ```sh
   oxidevault-cli run -- /usr/bin/printenv APP_MODE
   oxidevault-cli run -- /usr/bin/printenv APP_MODE DEMO_USER
   ```

4. **Desktop.** Unlock. **What ran while the vault was locked** lists the command, its count and the first and last times. Choose **Dismiss**. If the header reads **Off for this vault**, choose **Enable local access**: the grant carries on.

5. **Desktop.** Lock again. This time choose **Stop all** on the lock screen, with no password. **Terminal B.** The command now answers `locked`.

6. **Desktop.** Unlock. The report shows the run and that the grant was stopped.

## Part 7: Pause a project

1. **Desktop.** Open the first project and choose **Pause project**. It shows **Paused** and its timed approvals end.
2. **Terminal B.** `run` ends with `suspended`. **Terminal C.** The second project still works: run `oxidevault-cli run -- /usr/bin/printenv APP_MODE`, then choose **Allow once**.
3. **Desktop.** Choose **Resume project**. Open **Activity** and filter by **Grant created**, **Grant used** or **Grant ended** to see each timed approval.

## Part 8: Fill a login in the browser

You need a Chromium-family browser in Applications and OpenSSL. The helper never downloads one. It finds Chromium, Google Chrome for Testing, Google Chrome or Microsoft Edge, or the executable in `OXIDEVAULT_BROWSER`.

1. **Desktop.** Create an entry with **New entry** (Command-N): any title, a made-up user name and password, and the URL `https://127.0.0.1:8443/login`. Save the entry and the vault.

2. **Desktop.** On the **Browser** tab choose **Register** on the browser's row.

3. **Terminal B.** One command starts the login page and a test browser with a fresh profile under the working folder and the extension loaded. It opens the login page without a certificate warning. For the bundle's extension add `--extension "$APP/Contents/Resources/browser"`.

   ```sh
   node "$OV/fixtures/local-access/browser-demo.mjs"
   ```

   If the browser ignores the load request, the helper prints the **Load unpacked** steps. Run it with `--dry-run` to see what it would start.

4. **Desktop.** Choose **Pair browser**. **Test browser.** Pin the extension, open it and choose **Pair with desktop**. Compare the codes and choose **Codes match**. **Desktop.** Choose **Allow once**.

5. **Test browser.** Open the extension on the login page and choose **Fill this login**. The popup says **Waiting for approval**. You can close it: the request stays open.

6. **Desktop.** Choose the entry, then **Allow once**. **Test browser.** The popup says **Filled**. The fields are filled and the form is not submitted. **Terminal B** does not print `The form was submitted.`

For Firefox 153 or later, register the Firefox row, start Firefox with `env HOME=/private/tmp/ov-walkthrough/home CFFIXED_USER_HOME=/private/tmp/ov-walkthrough/home` and its own `--no-remote --profile`, load `$APP/Contents/Resources/browser-firefox/manifest.json` from `about:debugging#/runtime/this-firefox`, and repeat steps 4 to 6. The temporary add-on and its pairing last until Firefox quits.

## Attended run in one script

`fixtures/local-access/attended.sh` wraps the steps above for a repeatable run on the Apple silicon development build. Run it from any folder.

| Subcommand | What it does |
| --- | --- |
| `prepare` | Builds the development bundle under `target/attended`, makes a throwaway folder under the temp folder with a copy of the sample vault, and prints the command that starts the bundled app on that copy. |
| `cli <folder>` | Runs the 18-step terminal walkthrough. It prints each command, its output and its exit status, and pauses at five gates until you press Return. |
| `chromium <folder>` | Starts the Chromium step driver in a visible browser against the bundled native host and the folder's access directory. |
| `firefox <folder>` | Starts the Firefox step driver the same way. |
| `clean <folder>` | Removes the folder. It refuses a path outside the temp folder or without the marker file that `prepare` writes. |

The script prints no vault value, token or pairing code. `OXIDEVAULT_SITE_PORT` sets the login page port for the browser drivers (default 52819).

What you still do by hand:

- Start the app with the printed command, unlock it and choose **Enable local access**.
- Compare each pairing code on the desktop with the terminal or the popup, and type the terminal code yourself.
- Answer every card on the desktop: allow, deny, allow for a time, pause, lock, stop all and revoke, as each gate says.
- For the browser drivers, choose **New entry** and give it the URL `https://127.0.0.1:<port>/login` with a made-up user name and password. The script never types a password.
- Check the Dock badge and the system notification when a card arrives.

The browser drivers read one step per line from the terminal: `action`, `click <op>`, `fire <op>`, `state`, `fields`, `reload`, `goto <path>`, `close`, `open`, `shot <file>`, `popshot <file>` and `quit`. Follow this scenario order: pair deny, pair allow, fill deny, fill allow, reload or navigate or close while waiting, expiry, paused, locked, revoked.

What it cannot cover: the Dock badge and notification, the look of the desktop, Safari, other Chromium-family browsers than the one the driver finds, and any platform other than macOS on Apple silicon. It does not replace the automated suites.

## Clean up

1. **Desktop.** Revoke the clients on the **Clients** tab, choose **Remove** for each browser registration on the **Browser** tab, choose **Turn off** and quit.

2. **Terminal B.** Press Control-C to stop the helper. Quit the test browser.

3. **Terminal A.**

   ```sh
   rm -r -- /private/tmp/ov-walkthrough
   ```

## Notes

- A command started by `run` receives a minimal environment: a fixed `PATH` of `/usr/bin:/bin:/usr/sbin:/sbin`, the caller's `HOME`, `TMPDIR`, `TERM`, `LANG`, `LC_ALL` and `LC_CTYPE`, and the template's keys. The command itself is found with your own `PATH`. A tool that starts helpers from another folder needs a wrapper script that names them by full path.
- Each client has one request waiting. A second request from it answers `busy`. Eight requests wait in total across clients.
- Closing the extension popup does not cancel a request. Choose **Cancel** in it to cancel.
- Inside a coding tool's sandbox, a `OxideVault is not accepting requests` message prints the socket path. Allow it in the tool's settings.
- When recording an attended result, note the build, macOS and browser versions, and each step where you hesitated. Leave out pairing codes, values and tokens.
