# Local access walkthrough

This walkthrough connects two projects and a browser to the synthetic vault, then tries single approvals, timed approvals, a timed approval that outlasts the vault lock, a pause, and the five checks of the debt gate: an entry move, **Not now**, a user switch, sleep and quit. It applies to the Apple silicon development build with local access protocol version 4. Use synthetic data only. Every command prints at most a literal such as `local`, never a bound value.

Each step names its window:

- **Terminal A** runs the desktop.
- **Terminal B** is the first project's terminal, in this folder.
- **Terminal C** is a second terminal with its own client label, in the second project.
- **Desktop** is the OxideVault window.
- **Test browser** is the Chromium-family browser the helper opens.

Requests from a terminal or browser do not count as activity in the desktop. After five minutes without input there, the vault locks and local access suspends. Unlock, choose **Resume local access** if asked, and repeat the step.

The project has two template files, `.env.oxidevault` and `.env.oxidevault.staging`, each with the aliases `demo_user`, `demo_value` and `mail_value`.

## Part 1: Prepare

1. **Terminal A.** At the repository root, build the test bundle. Skip this if a bundle for this revision exists. It needs Node 22.12 or later, npm and the contributor Rust toolchain.

   ```sh
   scripts/mac-bundle.rs dev target/attended
   ```

2. **Terminal A.** Set up the working folder and start the desktop on a copy of the vault.

   ```sh
   export OV="$PWD"
   export APP="$OV/target/attended/OxideVault.app"
   export W=/private/tmp/ov-walkthrough
   export OXIDEVAULT_ACCESS_DIR="$W/profile"
   mkdir -p "$W/home" "$W/second"
   cp fixtures/kdbx/interop-sample.kdbx "$W/vault.kdbx"
   env HOME="$W/home" CFFIXED_USER_HOME="$W/home" "$APP/Contents/MacOS/OxideVault" "$W/vault.kdbx"
   ```

3. **Terminal B.** At the repository root, put the bundled CLI on the search path and enter the project.

   ```sh
   export OV="$PWD"
   export APP="$OV/target/attended/OxideVault.app"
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

5. **Desktop.** A pairing card appears in **Waiting for you**. It says how long the pairing lasts. **Pair** is unavailable for half a second. Choose it. Then choose **Add** on **Add this project?**.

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

8. **Second window for Terminal B.** Repeat Terminal B’s environment setup with the same disposable profile and client label. Run `oxidevault-cli watch`. Keep it visible for the next requests. A pending command from B should appear within two seconds. Decide on the desktop. Check **3** for time and uses left after a timed approval and **4** for activity. Requests from the separately paired Terminal C should stay out of this view. Locking or covering the vault should clear the rows. Press **q** to quit.

## Part 3: A second project and a labelled terminal

1. **Terminal C.** Start at the repository root in a new terminal. Make a second project with one alias.

   ```sh
   export OV="$PWD"
   export APP="$OV/target/attended/OxideVault.app"
   export OXIDEVAULT_ACCESS_DIR=/private/tmp/ov-walkthrough/profile
   export PATH="$APP/Contents/MacOS:$PATH"
   export OXIDEVAULT_CLIENT=second
   printf 'APP_MODE=second\nDEMO_USER={{demo_user}}\n' > /private/tmp/ov-walkthrough/second/.env.oxidevault
   cd /private/tmp/ov-walkthrough/second
   ```

2. **Desktop.** Choose **Pair terminal**. **Terminal C.** Run `oxidevault-cli pair`. Compare the codes and type the code. **Desktop.** Choose **Pair**. The **Clients** tab now lists a **Client label** of `second`. A label keeps its own token file, so this terminal waits on its own request and does not queue behind Terminal B.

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

## Reuse bindings in a linked Git worktree

In a second checkout, open the same project subfolder and run `oxidevault-cli setup` with the same environment as the first project. Use `setup --env preview` for the environment named `preview`. Leave off `--env` for an unnamed environment. A named `default` uses a separate template.

1. Check the destination and choose **Add** to let the desktop read its template.
2. If the desktop finds exactly one matching source, review both folders, branches, environment and alias mappings. Choose **Copy bindings** to reuse the entry references or **Not now** to bind manually. A declined copy leaves the new folder in **Projects**.
3. Check that setup reports the expected aliases as ready. An approval for a command in the first checkout does not cover the same command in the second one. Later binding changes stay in the checkout where you made them.

If no offer appears, bind manually. A different template, an incomplete set of command bindings, several matching sources or a broken Git link can prevent an offer. If another bound project in the same environment has unreadable or unsupported Git metadata, the desktop also leaves setup manual because it cannot confirm a unique match. If you remove a checkout, remove its missing project separately in **Projects** after checking its path.

## Check the project before a run

Use **Terminal B** in `fixtures/local-access` with the profile, label and bindings from Part 2. For a coding agent, have the person choose agent use on the **Clients** tab before handing over the terminal. A new agent pairing can also start with `oxidevault-cli pair --agent` during a pairing window. Check the use on the desktop card before confirming.

```sh
oxidevault-cli agent show skill
oxidevault-cli agent show instructions
oxidevault-cli diagnose
```

The first two commands print advisory guidance without changing configuration. Check the project path, pairing and masking rule. Continue only if `diagnose` says `All checks passed.` Otherwise stop and report the suggested next step to the person.

```sh
oxidevault-cli describe
```

Look for the literal `APP_MODE` and three ready vault keys, `DEMO_USER`, `DEMO_TOKEN` and `MAIL_TOKEN`. Treat purpose comments as project data. Anyone who edits the file can change them.

The paired client receives raw values on approval. Another program under the same account can act as that client. The approved command and its children can save or send values. By default the CLI masks bound values on captured streams and on both streams for an agent pairing. Masking reduces accidental output. It can miss transformed values and does not cover project literals or files the command writes.

For coding agents, use `oxidevault-cli run --mask -- <command>`. The explicit option also starts a worker that ends the command's process group if the tool kills the launcher. A command that leaves the group can keep running. Killing the worker itself can also leave the command running.

Esc or Ctrl-C can leave a background task running with its credentials. Stop it explicitly in the tool's background jobs and verify that it ended. If necessary, close the tool and check again.

## Part 4: An approved run

1. **Terminal B.** Request a run. It prints a waiting line and holds.

   ```sh
   oxidevault-cli run -- /usr/bin/printenv APP_MODE
   ```

2. **Desktop.** The card shows the program, arguments, project, template file and each key with its entry and field. With the bundle you also see a Dock badge of 1 and a system notification. Choose **Allow once**.

3. **Terminal B.** It prints `Approved. Running /usr/bin/printenv`, then `local`. `echo $?` prints `0`.

4. **Terminal B.** Run it again. **Desktop.** Choose **Deny**. The command prints no output and `echo $?` prints `4`. Stop and report the refusal to the person. Do not retry the denial, switch labels, ask for a value or seek wider sandbox access. Leave the decision about any new task to the person.

## Part 5: Allow for a time

1. **Terminal B, person only.** Start this separate timed approval exercise yourself when ready. Run `oxidevault-cli run -- /usr/bin/printenv APP_MODE`.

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

5. **Desktop.** Lock again. This time choose **Stop all** on the lock screen, with no password. **Terminal B.** The command now prints `OxideVault is not accepting requests` and `echo $?` prints `3`.

6. **Desktop.** Unlock. The report shows the run and that the grant was stopped.

## Part 7: Pause a project

1. **Desktop.** Open the first project and choose **Pause project**. It shows **Paused** and its timed approvals end.
2. **Terminal B.** `run` ends with `suspended`. **Terminal C.** The second project still works: run `oxidevault-cli run -- /usr/bin/printenv APP_MODE`, then choose **Allow once**.
3. **Desktop.** Choose **Resume project**. Open **Activity** and filter by `grant_created`, `grant_used` or `grant_ended` to see each timed approval.

## Part 8: Fill a login in the browser

The loopback fixture also serves `/username`, `/password` and `/formless` on the same HTTPS origin. For each page, request a fresh fill. Check the fields listed on the desktop before approving. The last page must say that scripts handle the login. Verify only the visible fields change and the page stays open. Test the shortcut and context menu separately and check that the shortcut types no character into a focused field.

You need a Chromium-family browser in Applications and OpenSSL. The helper never downloads one. It finds Chromium, Google Chrome for Testing, Google Chrome or Microsoft Edge, or the executable in `OXIDEVAULT_BROWSER`.

1. **Desktop.** Create an entry with **New entry** (Command-N): any title, a made-up user name and password, and the URL `https://127.0.0.1:8443/login`. Save the entry and the vault.

2. **Desktop.** On the **Browsers** tab choose **Register** on the browser's row.

3. **Terminal B.** One command starts the login page and a test browser with a fresh profile under the working folder and the extension loaded. It opens the login page without a certificate warning. For the bundle's extension add `--extension "$APP/Contents/Resources/browser"`.

   ```sh
   node "$OV/fixtures/local-access/browser-demo.mjs"
   ```

   If the browser ignores the load request, the helper prints the **Load unpacked** steps. Run it with `--dry-run` to see what it would start.

4. **Desktop.** Choose **Pair browser**. **Test browser.** Pin the extension, open it and choose **Pair with desktop**. Compare the codes and choose **Codes match**. **Desktop.** Choose **Pair**. The card says that a Firefox pairing ends when Firefox quits and that any other lasts until it is revoked.

5. **Test browser.** Open the extension on the login page and choose **Fill this login**. The popup says **Waiting for approval**. You can close it: the request stays open.

6. **Desktop.** Choose the entry, then **Allow once**. **Test browser.** The popup says **Filled**. The fields are filled and the form is not submitted. **Terminal B** does not print `The form was submitted.`

For Firefox 153 or later, register the Firefox row, start Firefox with `env HOME=/private/tmp/ov-walkthrough/home CFFIXED_USER_HOME=/private/tmp/ov-walkthrough/home` and its own `--no-remote --profile`, load `$APP/Contents/Resources/browser-firefox/manifest.json` from `about:debugging#/runtime/this-firefox`, and repeat steps 4 to 6. The temporary add-on and its pairing last until Firefox quits.

## Part 9: Checks added by the debt gate

Each check below needs the approval from a `run` of `oxidevault-cli run -- /usr/bin/printenv APP_MODE` in Terminal B. Answer each card within 60 seconds. If a result differs, record the step, what you saw and the build, macOS and browser versions. Leave out pairing codes, values and tokens.

### A timed approval ended by moving its entry

1. **Terminal B.** Run the command. **Desktop.** Choose **Allow for…**, **15 minutes**, leave **Keep working after the vault locks** empty, and choose **Allow for 15 minutes**. Terminal B prints `Covered by a grant until`, `(use 1 of 100)` and `local`.

2. **Terminal B.** Run it again. It prints `(use 2 of 100)` with no card.

3. **Desktop.** In the entry list right-click **Example Login** and choose **Move to group…**. On **Move an entry that local access uses?** choose **Choose where to move it**, pick **Email** and confirm. The status line reads **Moved.** Do not save.

4. **Terminal B.** Run the command again. **Desktop.** A card appears. Terminal B does not print `Covered by a grant`. Choose **Deny**: the command prints nothing and `echo $?` prints `4`.

5. **Desktop.** In **Activity**, filter by `grant_ended`. The newest row for this approval names `entry_changed`, and **Active grants** lists no approval.

Recycling or deleting the entry, or changing any of its fields, tags or attachments, ends an approval the same way. Renaming a group does not.

### Not now, then the same request

1. **Terminal B.** Make a folder that is not added yet, with a template that holds only an alias, and run `setup` in it. The script's `prepare` makes such a folder as `second`.

   ```sh
   mkdir -p /private/tmp/ov-walkthrough/third
   printf 'APP_MODE=third\nDEMO_USER={{demo_user}}\n' > /private/tmp/ov-walkthrough/third/.env.oxidevault
   cd /private/tmp/ov-walkthrough/third
   oxidevault-cli setup
   ```

2. **Desktop.** **Add this project?** appears. Choose **Not now**.

3. **Terminal.** `setup` ends within a few seconds. It prints `declined on the desktop; this folder can ask again in` and a wait of 1 to 30 seconds, then the next step. `echo $?` prints `4`. It does not print `expired`.

4. **Terminal.** At once, run `oxidevault-cli run -- /usr/bin/printenv APP_MODE` in the same folder. It prints the same message with a shorter wait, no card appears on the desktop, and `echo $?` prints `4`.

5. **Terminal.** After the wait, run `setup` again. The card appears again. Choose **Not now** again, or **Add** to keep the folder. Then return to the first project with `cd "$OV/fixtures/local-access"`.

### Quit ends timed approvals

1. **Terminal B.** Run the command. **Desktop.** Choose **Allow for…**, **15 minutes**, leave the box empty, and choose **Allow for 15 minutes**. Run it again: `Covered by a grant`, `(use 2 of 100)`.

2. **Desktop.** Quit with Command-Q. Quitting does not ask about unsaved changes, so an unsaved entry move is lost. The vault is a copy.

3. **Terminal B.** Run the command. It prints `OxideVault is not accepting requests`, and `echo $?` prints `3`.

4. **Terminal A.** Start the desktop again with the last command of Part 1, step 2. **Desktop.** Unlock and choose **Enable local access**. The terminal is still paired.

5. **Terminal B.** Run the command. A card appears and the output has no `Covered by a grant`. Choose **Deny**. In **Activity**, filtered by `grant_ended`, the approval from before the quit says `quit`.

### A fast user switch away and back (needs a person)

This needs a second macOS account with Fast User Switching on. Local access turns off within the two-second recheck, which compares the owner of the console device with the app's user. It was observed with a switch to the login window (**Login Window…** in the user menu). A locked screen is not a switch.

1. **Terminal B.** Run the command and allow it for 15 minutes with the box empty. It prints `Covered by a grant until`.

2. **Person.** Switch to the second account with Fast User Switching. Stay there at least 10 seconds. In a terminal of that account run `stat -f %Su /dev/console` and note the answer. Switch back and log in. Do not touch the desktop window yet.

3. **Terminal B.** Run `oxidevault-cli status` and then the command. Both print `OxideVault is not accepting requests` and `echo $?` prints `3`. No card appears.

4. **Desktop.** The window shows `Local access was turned off because another user took over this computer. Turn it on to use it again.` Unlock the vault if it is locked. Local access has not reopened by itself. Choose **Turn on** (**Enable local access** in the header).

5. **Terminal B.** Run the command. A card appears and the output has no `Covered by a grant`. Choose **Deny**. In **Activity**, filtered by `grant_ended`, the approval says `logout`.

If the result differs, record: the macOS version; the `stat` answer from the second account; how long you stayed away; whether the notice showed; whether the command was still covered or local access was still on after you came back; and whether local access reopened without **Turn on**. A switch that is not detected stays a stated limit in the threat model.

### Sleep past the end of a timed approval (needs a person)

This needs a Mac that can sleep for seven minutes. It checks that the grant clock counts the time the machine sleeps. Locking the screen is not enough: choose **Sleep** in the Apple menu.

1. **Terminal B.** Run the command. **Desktop.** Choose **Allow for…**, **Custom…**, enter `5`, choose **minutes**, tick **Keep working after the vault locks** and choose **Allow for 5 minutes**. Terminal B prints `Covered by a grant until` and a clock time. Note the time. Run it again: `(use 2 of 100)`.

2. **Person.** Put the Mac to sleep from the Apple menu. Leave it asleep for at least seven minutes, so the approval ends while it sleeps. Wake it and log in. Do not touch the desktop window yet.

3. **Terminal B.** Run the command. The output has no `Covered by a grant`. It prints `locked` or `OxideVault is not accepting requests` and `echo $?` prints `3`, or a card appears.

4. **Desktop.** Unlock if asked and choose **Enable local access** if the header reads **Off for this vault**. In **Activity**, filtered by `grant_ended`, the approval says `lifetime`, not `locked`.

If the command was still covered after the end time, the clock did not count the sleep. Record the macOS version, the end time, the wake time, the length of the sleep and the reason in **Activity**.

## Attended run in one script

`fixtures/local-access/attended.sh` wraps the steps above for a repeatable run on the Apple silicon development build. Run it from any folder. It prints each command, its exit status and what you should see, and it checks the exit status and the key words of the output for you. A failed check prints `CHECK FAILED` and the run goes on, so record every such line. Local access protocol version 4 is the one it expects.

Use the subcommands in this order: `prepare`, `check`, the modes, `clean`. Before the first `prepare`, `check` reports the bundle as missing and exits 1. The script makes its own folder, `/private/tmp/oxidevault-attended.` and six characters, and prints it. The parts above use `/private/tmp/ov-walkthrough` instead. Use one or the other for a run, not both. The script also runs the entry move before the pause and the lock, where the parts above put it last.

| Subcommand | What it does |
| --- | --- |
| `help` | Prints the usage. |
| `check` | Reports what each mode needs: the bundle, Node, OpenSSL, Playwright, the browsers and the port. It builds and writes nothing. |
| `prepare [--reuse]` | Builds the development bundle under `target/attended` (or reuses it), makes a throwaway folder under `/private/tmp` with a copy of the sample vault and a second project template, and prints the command that starts the bundled app on that copy. |
| `cli <folder>` | Runs the terminal walkthrough, pausing at each gate until you press Return. |
| `chromium <folder>` | Opens a visible Chromium-family browser with the extension from the bundle, sends the scenario steps to it and waits at each gate. |
| `firefox <folder>` | The same for Firefox 153 or later. |
| `clean <folder>` | Removes the folder. It refuses a path outside the temp folders or without the marker file that `prepare` writes. |

The throwaway folder is under `/private/tmp` because the desktop's socket path, `<folder>/profile/ipc/broker.sock`, must fit in 103 bytes. A folder under the per-user temporary folder is too long for it, so the desktop could not open its endpoint. The script refuses a folder whose path is too long.

The script prints no vault value, token or pairing code. A pairing code in a browser state line is replaced with `hidden`. `OXIDEVAULT_SITE_PORT` sets the login page port for the browser modes (default 52819).

### Gates of the terminal walkthrough

The gates are in this order. Each names what you do on the desktop and what you should see. A step that needs a card tells you the choice before the command runs.

| Gate | You do | You should see |
| --- | --- | --- |
| 1 | Unlock the vault and choose **Enable local access**. | Header on. `status` then says this terminal is not paired, exit 3. |
| 2 | Choose **Pair terminal**. | The pairing window opens for two minutes. `setup` follows at once. |
| `setup` | Compare the code, type it in the terminal, **Pair**, **Add**, then bind the three aliases on the **Projects** tab. | `setup` prints each alias as `ready` and ends with exit 0. |
| 3 | Move **Example Login** to **Email**. | **Moved.** The next run asks again. See part 9. |
| 4 | Check **Activity**, filtered by `grant_ended`. | `entry_changed` for the approval. |
| 5 | Choose **Pause**. | `run` ends with `suspended`, exit 3. |
| 6 | Choose **Resume**, then answer the next card with **Allow for…**, **4 hours** and **Keep working after the vault locks**. | `Covered by a grant until`. |
| 7 | Lock with Command-L. If it asks about unsaved changes, choose **Save and lock**. | The approved command still runs. A different command ends with `locked`, exit 3. |
| 8 | Choose **Stop all** on the lock screen. | The command ends with exit 3. |
| 9 | Unlock and choose **Enable local access** if the header reads **Off for this vault**. | Local access on. |
| **Not now** | Choose **Not now** on **Add this project?**, twice. | `declined on the desktop; this folder can ask again in N s`, exit 4, also for `run`. |
| Quit | Allow the command for 15 minutes, quit with Command-Q, start the app again with the printed command, unlock, **Enable local access**. | Exit 3 and `OxideVault is not accepting requests` after the quit. A card after the restart. |
| User switch | Optional, needs a person. Switch to another account and back. | Local access off, a notice, exit 3, and a card after **Turn on**. See part 9. |
| Sleep | Optional, needs a person. Sleep for seven minutes with a 5 minute approval. | No `Covered by a grant` after the wake. See part 9. |
| Last | Revoke this terminal on the **Clients** tab. | `status` says `unpaired`, exit 3. |

The two optional steps ask `Run this step now? [y/N]`. The end of the run lists any you skipped, so a skipped step is not counted as passed.

### Scenarios of the browser modes

The browser modes load the extension from the bundle, not from the working tree, and send the steps themselves. You answer the gates. The second tab of the test browser is the extension page. Bring it to the front to read the pairing code. The driver returns to the login page by itself for each fill.

Keep part of the desktop window visible during the run: macOS does not redraw a window that is fully covered. The vault locks after five minutes without input in it. In the throwaway home no browser has a folder yet, so the browser's row reads **Installed, not opened yet** on the **Browsers** tab when its application is in `/Applications` or `~/Applications`, and sits under **Not installed** when it is not. **Register** works there. The scenario order is: pair then **Deny**, pair then **Pair**, fill then **Deny**, fill then **Allow once**, reload, navigate and close while waiting, expiry, paused, locked, revoked. The script reads the extension's phase after each step and checks it.

Before the first step the script pauses until you have done this on the desktop: unlock, **Enable local access**, **New entry** with the user name `synthetic-user`, the password `synthetic-password` and the URL `https://127.0.0.1:<port>/login`, saved, and **Register** on the browser's row of the **Browsers** tab. The values are synthetic and public on purpose: the `fields` check compares the filled fields with them. You type them yourself, because the script never types a password.

| Scenario | You do | You should see |
| --- | --- | --- |
| Pair, Deny | **Pair browser**; compare the six digits in the browser's extension tab with the desktop and confirm; **Deny**. | Phase `compare`, then `denied`. |
| Pair, approve | The same, then **Pair**. | Phase `paired`. |
| Fill, Deny | **Deny** the fill card. | Phase `desktop_approval`, then `denied`. The fields are empty. |
| Fill, Allow once | Choose the entry, then **Allow once**. | Phase `filled`. Both fields hold the synthetic login. |
| Reload, navigate, close | If a card is still showing, **Deny**. | Phase `document_changed` (or a cancelled phase). |
| Expiry | Leave the card unanswered for about a minute. | Phase `expired` (or `timeout`). |
| Paused | **Pause**, then **Resume**. | Phase `suspended`. |
| Locked | Lock with Command-L, then unlock and **Enable local access**. | Phase `locked`. |
| Revoked | Revoke the browser on the **Clients** tab. | Phase `unpaired`. |

The Chromium mode needs a Chromium-family browser that accepts a debugging load of an unpacked extension, and Playwright outside the repository. Set them once:

```sh
export PW=/private/tmp/ov-playwright
npm install --prefix "$PW" --ignore-scripts playwright
export PLAYWRIGHT_MODULE="$PW/node_modules/playwright"
export CHROMIUM_EXECUTABLE=/Applications/Chromium.app/Contents/MacOS/Chromium
```

The Firefox mode finds Firefox in `/Applications`, or uses `FIREFOX_EXECUTABLE`, and ends with `NOT RUN` and status 77 if it is older than 153. Both modes need OpenSSL. `attended.sh check` shows what is missing. Each browser step waits for the desktop for up to three minutes, so a person has time to answer.

What you still do by hand:

- Start the app with the printed command, unlock it and choose **Enable local access**.
- Compare each pairing code on the desktop with the terminal or the extension tab, and type the terminal code yourself.
- Answer every card on the desktop and every gate, as each says.
- For the browser modes, create the entry with the synthetic values above.
- Check the Dock badge and the system notification when a card arrives.
- For the user switch and sleep steps, be at the machine.

What it cannot cover: the Dock badge and notification, the look of the desktop, Safari, other Chromium-family browsers than the one you name, and any platform other than macOS on Apple silicon. It does not replace the automated suites.

### Exit statuses

| Status | Meaning |
| --- | --- |
| 0 | Done. |
| 2 | Usage error, or an invalid template or request. |
| 3 | The desktop could not serve the request: not paired, locked, local access off or suspended, busy, a missing binding, or not accepting requests. |
| 4 | The request was refused: `denied`, `declined` with the wait, `expired`, `cancelled`, or a changed plan or binding. |
| 5 | A protocol or transport error, including a version mismatch, or a provider failure. |
| 7 | A client over its rate or cooling down. The CLI understands it, and the desktop does not send it yet. |

A version mismatch prints `this CLI speaks version 4 and the desktop speaks version N` when the desktop is at version 4 or later. Against a version 3 desktop it prints `this CLI speaks version 4 and the desktop is older`.

## Clean up

1. **Desktop.** Revoke the clients on the **Clients** tab, choose **Remove** for each browser registration on the **Browsers** tab, choose **Turn off** and quit.

2. **Terminal B.** Press Control-C to stop the helper. Quit the test browser. Run `fixtures/local-access/attended.sh clean <folder>` for a folder made by `prepare`.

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

## Check a synthetic hook event offline

Run `oxidevault-cli agent show hooks` to inspect the optional user settings. Check the host names, absolute executable paths and one-second timeouts. Printing the examples should leave both profiles unchanged. Leave the examples uninstalled for this offline check.

In an empty folder, pipe each event to the CLI. Inspect the exit status immediately after each command. No coding tool, vault or installed hook is needed.

```sh
printf '%s\n' '{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"git status"}}' | oxidevault-cli scan --hook codex
printf '%s\n' '{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"demo --password=synthetic"}}' | oxidevault-cli scan --hook claude-code
```

The first exits 0 silently. The second exits 2 with one warning on stderr. Try the same events with the host names swapped. Expect the same outcomes. Neither command inside the JSON runs. This verifies the CLI response only. A live host can retain the input and controls whether it invokes a hook or respects its response.

## Check one command offline

With the bundled CLI on your path, try these synthetic examples in any empty folder. The desktop can stay closed. The scanner reads one proposed command from standard input and never runs it. Keep real values out of your shell history.

```sh
printf '%s\n' 'demo --password=synthetic' | oxidevault-cli scan --command
printf '%s\n' 'oxidevault-cli run -- demo' | oxidevault-cli scan --command --json
printf '%s\n' "demo 'unfinished" | oxidevault-cli scan --command --json
```

Check `echo $?` immediately after each pipeline. The first reports a password flag at argument 2 and exits 6. The second returns `clean` and exits 0. It assumes the example program reads credentials from its environment. The third returns `uncheckable` and exits 6. Fix the quoting before checking again. Review the command yourself even after a clean result.

## Check a disposable project offline

Use an empty disposable Git project. In a new file, put `API_TOKEN=synthetic` on line 2. Stage that file in the disposable project and replace the working copy with ordinary text. Run `oxidevault-cli scan --json`. Expect one index finding on line 2, exit 6 and no excerpt. Restage the clean file and check for exit 0. No commit is needed.

Plain `scan` checks working files, project agent settings and staged changes. For a separate home check use a disposable home with only synthetic settings. The `--home` option adds Claude settings, local settings and instructions under `.claude`, Codex config, hooks and instructions under `.codex`, and `.mcp.json` at the home root. Inspect skipped files even after exit 0. Exit 5 means a read or traversal failed. Correct the problem and retry.

## Exact comparison in a disposable project

Use a separate paired test profile, a disposable project and a copy of the sample vault. Set a test password field to a synthetic marker of at least 20 bytes and bind it to a template alias in the test project. Put the marker on line 2 of a working file, outside the template. Avoid shell history and use only synthetic data.

1. From the registered project root run `oxidevault-cli scan --exact`. Check the client, folder, environment, file count, read budget and eligible count. Deny once and check that no report appears.
2. Retry and choose **Allow once**. Find the relative file, line 2 and alias on the desktop. Check that neither the report nor the clipboard contains a value. Use **Copy report**, compare the clipboard with the displayed report and dismiss it. Check that the app clears its copy.
3. Replace the marker with the same number of unrelated bytes. Repeat with one and then several matches in the same files. Compare terminal output, diagnostic output and exit status for each run, including `--json` runs. Expect the same receipt for equal coverage. Exit 0 means a valid receipt. Read the desktop report for findings.
4. Confirm that Activity records the decision without matches. Lock the test vault and check that the report disappears. Close the app and remove the disposable profile, project and vault copy.

For a named environment use `--exact --env NAME`. The comparison excludes staged blobs and additional home settings. If the selection exceeds the limits, use a smaller registered project and retry. Each attempt needs its own consent.

## Git over HTTPS

Use a disposable repository and a paired test terminal. On **Clients**, verify that the terminal is listed as **person**. If its use is unset, choose **Set to person** only for your own terminal. On **Projects**, choose **Add Git host…** and enter the HTTPS host without a scheme or path. Include a port only if Git sends it. Pick a synthetic login and the field to use as its password. Save the binding.

Run `oxidevault-cli git-credential setup git.example.test` from the repository, substituting your test host. This prints the shared configuration file, the affected checkouts and the commands for setup and undo. Review all of them. Apply the printed reset and helper together. Run `oxidevault-cli diagnose --git git.example.test` before use. If it cannot verify the order, undo the change before running Git. Repeat the diagnostic after any configuration change.

Only approve a request you initiated. The program asking receives the credential and supplies the host and optional path. The path may be absent. Never print a helper response. Run the two undo commands before making other changes to that key, then remove the binding under **Git hosts**. Undo affects all linked checkouts.

To exercise setup, a push and rollback without a vault, run the isolated fixture on macOS with Git, Python 3 and OpenSSL installed. It uses a temporary paired service and an HTTPS receiver on loopback.

```sh
cargo test --locked -p oxidevault-cli --test git_credential -- --ignored
```
