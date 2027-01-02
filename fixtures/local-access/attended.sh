#!/bin/sh
# @see docs/specs/300-local-access/spec.md [FR-1]
# @see docs/specs/300-local-access/design.md [DES-OVR]
# Single entry point for the attended local-access run against the bundled development app.
# It prints commands, step names and exit codes. It never prints a vault value, a token or a
# pairing code. Use synthetic data only. See README.md in this folder.
#
#   attended.sh help               print this usage
#   attended.sh check              report what the modes need; build nothing, write nothing
#   attended.sh prepare [--reuse]  build the bundle, make a throwaway folder, print the app command
#   attended.sh cli <workdir>      the terminal walkthrough, with gates for the person
#   attended.sh chromium <workdir> the Chromium-family browser extension scenarios, with gates
#   attended.sh firefox <workdir>  the Firefox extension scenarios, with gates
#   attended.sh clean <workdir>    remove a folder made by prepare
#
# Writes: the bundle under target/attended, the build's own output, and the throwaway folder
# under /private/tmp. Nothing else. The folder is short on purpose: the broker's socket path
# must fit in 103 bytes, which a folder under the per-user temporary folder does not.
set -u

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
SELF="$HERE/attended.sh"
BUNDLE_DIR="$ROOT/target/attended"
APP="$BUNDLE_DIR/OxideVault.app"
BIN="$APP/Contents/MacOS"
MARKER=.oxidevault-attended
PORT=${OXIDEVAULT_SITE_PORT:-52819}
BASE=/private/tmp
# The longest socket path the platform accepts is 103 bytes. Leave a margin.
SOCKET_LIMIT=100
SOCKET_TAIL=/profile/ipc/broker.sock

die() {
    printf 'attended.sh: %s\n' "$1" >&2
    exit 1
}

usage() {
    cat <<EOF
usage: attended.sh <subcommand> [folder]
  help               print this usage
  check              report what the modes need; build nothing, write nothing
  prepare [--reuse]  build the bundle, make a throwaway folder, print the app command
  cli <folder>       the terminal walkthrough, with gates for the person
  chromium <folder>  the Chromium-family browser extension scenarios, with gates
  firefox <folder>   the Firefox extension scenarios, with gates
  clean <folder>     remove a folder made by prepare
EOF
}

# The folder must exist and carry the marker that prepare writes.
need_workdir() {
    [ -n "${1:-}" ] || die "name the folder printed by prepare"
    [ -d "$1" ] || die "no such folder: $1"
    [ -f "$1/$MARKER" ] || die "not a folder made by prepare: $1"
    WORK=$(cd "$1" && pwd -P)
    socket="$WORK$SOCKET_TAIL"
    [ "${#socket}" -le "$SOCKET_LIMIT" ] || die "the socket path would be too long (${#socket} bytes): run prepare again"
}

need_bundle() {
    [ -x "$BIN/oxidevault-cli" ] || die "no bundle yet: run '$SELF prepare' first"
}

# The command that starts the bundled app on the copy. Printed by prepare and again by the
# steps that quit and restart it.
app_command() {
    printf '  env OXIDEVAULT_ACCESS_DIR=%s HOME=%s CFFIXED_USER_HOME=%s \\\n' "$WORK/profile" "$WORK/home" "$WORK/home"
    printf '    %s/OxideVault %s\n' "$BIN" "$WORK/vault.kdbx"
}

prepare() {
    reuse=0
    [ "${1:-}" = "--reuse" ] && reuse=1
    cd "$ROOT" || exit 1
    if [ "$reuse" = 1 ] && [ -x "$BIN/oxidevault-cli" ] && [ -x "$BIN/oxidevault-tui" ]; then
        printf 'Reusing the bundle at %s\n' "$APP"
    else
        command -v rust-script >/dev/null 2>&1 || die "rust-script is not installed (the bundle build needs it)"
        CARGO_TARGET_DIR="$ROOT/target" "$ROOT/scripts/mac-bundle.rs" dev "$BUNDLE_DIR" || die "bundle build failed"
    fi
    [ -d "$BASE" ] || die "no $BASE folder"
    WORK=$(mktemp -d "$BASE/oxidevault-attended.XXXXXX") || die "cannot make a working folder"
    WORK=$(cd "$WORK" && pwd -P)
    : >"$WORK/$MARKER"
    socket="$WORK$SOCKET_TAIL"
    if [ "${#socket}" -gt "$SOCKET_LIMIT" ]; then
        rm -r -- "$WORK"
        die "the socket path would be too long (${#socket} bytes)"
    fi
    mkdir -p "$WORK/profile" "$WORK/home" "$WORK/second"
    # The desktop refuses a local access folder that other users can read.
    chmod 700 "$WORK/profile" || die "cannot restrict the local access folder"
    cp "$ROOT/fixtures/kdbx/interop-sample.kdbx" "$WORK/vault.kdbx" || die "cannot copy the sample vault"
    # The second folder of the walkthrough. Its template holds no value, only an alias.
    printf 'APP_MODE=second\nDEMO_USER={{demo_user}}\n' >"$WORK/second/.env.oxidevault"
    printf '\nStart the app on the copy (the sample vault password is in fixtures/README.md):\n\n'
    app_command
    printf '\nThen, in other terminals:\n'
    printf '  %s cli %s\n' "$SELF" "$WORK"
    printf '  %s chromium %s\n' "$SELF" "$WORK"
    printf '  %s firefox %s\n' "$SELF" "$WORK"
    printf '  %s clean %s\n' "$SELF" "$WORK"
    printf '\nWorking folder: %s\n' "$WORK"
}

# One line of the check report.
item() {
    printf '  %-8s %s\n' "$1" "$2"
}

# Report what each mode needs. Nothing is built, started or written.
check() {
    missing=0
    printf 'Bundle\n'
    for program in OxideVault oxidevault-cli oxidevault-tui oxidevault-native-host; do
        if [ -x "$BIN/$program" ]; then item ok "$program"; else item MISSING "$program (run prepare)"; missing=1; fi
    done
    for target in browser browser-firefox; do
        if [ -f "$APP/Contents/Resources/$target/manifest.json" ]; then
            item ok "extension $target"
        else
            item MISSING "extension $target (run prepare)"
            missing=1
        fi
    done
    printf 'Tools\n'
    if command -v rust-script >/dev/null 2>&1; then item ok rust-script; else item "needed" "rust-script, for prepare"; fi
    if command -v node >/dev/null 2>&1; then
        item ok "node $(node --version 2>/dev/null)"
    else
        item MISSING "node, for chromium and firefox"
        missing=1
    fi
    if command -v openssl >/dev/null 2>&1; then item ok openssl; else item MISSING "openssl, for chromium and firefox"; missing=1; fi
    printf 'Chromium\n'
    if command -v node >/dev/null 2>&1 && node -e '
        const { createRequire } = require("node:module");
        createRequire(process.argv[1])(process.env.PLAYWRIGHT_MODULE || "playwright");
    ' "$ROOT/extensions/browser/tests/browser-fixture.mjs" 2>/dev/null; then
        item ok "Playwright resolves"
    else
        item MISSING "Playwright: install it outside the repository and set PLAYWRIGHT_MODULE (see README.md)"
        missing=1
    fi
    if [ -n "${CHROMIUM_EXECUTABLE:-}" ] && [ -x "$CHROMIUM_EXECUTABLE" ]; then
        item ok "CHROMIUM_EXECUTABLE is set"
    elif [ -x /Applications/Chromium.app/Contents/MacOS/Chromium ]; then
        item ok "Chromium in /Applications"
    else
        item MISSING "CHROMIUM_EXECUTABLE: set it to the executable of a Chromium-family browser"
        for name in "Google Chrome for Testing" "Microsoft Edge" "Google Chrome"; do
            [ -x "/Applications/$name.app/Contents/MacOS/$name" ] && item found "$name in /Applications"
        done
        missing=1
    fi
    printf 'Firefox\n'
    if [ -n "${FIREFOX_EXECUTABLE:-}" ] && [ -x "$FIREFOX_EXECUTABLE" ]; then
        item ok "FIREFOX_EXECUTABLE is set (the driver checks that it is version 153 or later)"
    elif [ -x /Applications/Firefox.app/Contents/MacOS/firefox ]; then
        item ok "Firefox in /Applications (the driver checks that it is version 153 or later)"
    else
        item MISSING "Firefox 153 or later: set FIREFOX_EXECUTABLE to its executable"
        missing=1
    fi
    printf 'Other\n'
    if command -v node >/dev/null 2>&1 && node -e '
        require("node:net").createServer().once("error", () => process.exit(1))
            .listen(Number(process.argv[1]), "127.0.0.1", function () { this.close(); });
    ' "$PORT" 2>/dev/null; then
        item ok "port $PORT is free"
    else
        item MISSING "port $PORT is busy: set OXIDEVAULT_SITE_PORT"
        missing=1
    fi
    sample="$BASE/oxidevault-attended.XXXXXX$SOCKET_TAIL"
    item ok "socket path of a new folder: ${#sample} bytes of $SOCKET_LIMIT"
    printf '\nThe person still has to: start the app, unlock it, enable local access and answer every card.\n'
    return "$missing"
}

# Failures that the script can tell from the output. A failed check does not stop the run:
# the person records the line and goes on.
bad=0
skipped=""
note_bad() {
    bad=$((bad + 1))
    printf '   CHECK FAILED: %s\n' "$1"
}

gate() {
    printf '\n-- GATE: on the desktop, %s.\n   Press Return here when done. ' "$1"
    read -r _ || exit 1
}

# An optional step that needs the person at the machine. Anything but y skips it, and the
# end of the run says so.
want() {
    printf '\n-- NEEDS A PERSON AT THE MACHINE: %s\n   Run this step now? [y/N] ' "$1"
    read -r answer || answer=n
    case $answer in
        y | Y | yes) return 0 ;;
        *)
            printf '   skipped\n'
            skipped="$skipped\n  $2"
            return 1
            ;;
    esac
}

step=0
say() {
    step=$((step + 1))
    printf '\n== %s. %s\n' "$step" "$1"
}

act() {
    printf '   [you]    %s\n' "$1"
}

expect() {
    printf '   [expect] %s\n' "$1"
}

# Print the command, run it, print the exit status.
run() {
    printf '$ %s\n' "$*"
    "$@"
    code=$?
    printf '[exit %s]\n' "$code"
}

# Like run, but keep the output for the checks that follow. Only for commands that print a
# literal or a message, never a bound value, and that need no terminal input.
runc() {
    printf '$ %s\n' "$*"
    "$@" >"$OUTFILE" 2>&1 </dev/null
    code=$?
    cat "$OUTFILE"
    printf '[exit %s]\n' "$code"
}

must_exit() {
    if [ "$code" = "$1" ]; then
        printf '   check ok: exit %s\n' "$1"
    else
        note_bad "expected exit $1, got $code"
    fi
}

must_have() {
    if grep -F -q -- "$1" "$OUTFILE"; then
        printf '   check ok: output has "%s"\n' "$1"
    else
        note_bad "expected the output to contain \"$1\""
    fi
}

must_lack() {
    if grep -F -q -- "$1" "$OUTFILE"; then
        note_bad "the output must not contain \"$1\""
    else
        printf '   check ok: output has no "%s"\n' "$1"
    fi
}

summary() {
    printf '\n== done\n'
    if [ -n "$skipped" ]; then
        printf 'Not run, so not covered by this result:%b\n' "$skipped"
    fi
    if [ "$bad" -gt 0 ]; then
        printf '%s check(s) failed. Record each CHECK FAILED line with the step number.\n' "$bad"
        exit 1
    fi
    printf 'Every automatic check passed. The desktop-side results are still yours to confirm.\n'
}

cli() {
    need_workdir "${1:-}"
    need_bundle
    OXIDEVAULT_ACCESS_DIR="$WORK/profile"
    OXIDEVAULT_CLIENT=demo-terminal
    export OXIDEVAULT_ACCESS_DIR OXIDEVAULT_CLIENT
    PATH="$BIN:$PATH"
    export PATH
    OUTFILE="$WORK/last-output"
    trap 'rm -f -- "$OUTFILE"' EXIT
    cd "$HERE" || exit 1
    cli=oxidevault-cli
    printf 'Terminal walkthrough. The app must be running on the copy from prepare.\n'
    printf 'A card on the desktop waits 60 s for an answer. The vault locks after five minutes\n'
    printf 'without input in the desktop window: unlock, choose Resume local access if asked, and\n'
    printf 'repeat the step.\n'

    gate "unlock the vault (password in fixtures/README.md) and choose Enable local access"
    say "Status before pairing"
    expect "This terminal is not paired; 'unpaired'; exit 3"
    runc "$cli" status
    must_exit 3
    gate "choose Pair terminal (the pairing window stays open for two minutes, so do this now)"
    say "Setup: pair this terminal and add the project"
    act "compare the code printed here with the one on the desktop, then type it here"
    act "Desktop: Pair on the pairing card (greyed for half a second), then Add on 'Add this project?'"
    act "Desktop: on the Projects tab bind demo_user to Example Login / UserName, demo_value to Example Login / Password, mail_value to Mail Account / Password"
    expect "setup prints each alias as ready as you bind it, then a run line; exit 0"
    printf '$ %s setup\n' "$cli"
    "$cli" setup
    code=$?
    printf '[exit %s]\n' "$code"
    must_exit 0
    say "Status"
    expect "Local access on, Vault unlocked, This terminal paired, 3 of 3 ready; exit 0"
    run "$cli" status
    must_exit 0
    say "Status as JSON"
    run "$cli" status --json
    say "Offline template check"
    run "$cli" check --offline
    say "Projects of this vault"
    run "$cli" projects

    say "Run, approve once"
    act "Desktop: Allow once"
    expect "'Approved. Running /usr/bin/printenv', then 'local'; exit 0"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 0
    must_have "local"
    say "Run, deny"
    act "Desktop: Deny"
    expect "no output; exit 4"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 4
    say "Run with a planted HOME: the child must get the real one"
    act "Desktop: Allow once"
    expect "'child HOME=' and your real home folder, not /nonexistent-planted-home; exit 0"
    printf '$ HOME=/nonexistent-planted-home %s run -- /bin/sh -c %s\n' "$cli" "'echo child HOME=\$HOME'"
    # shellcheck disable=SC2016 # the child shell expands HOME, not this one
    HOME=/nonexistent-planted-home "$cli" run -- /bin/sh -c 'echo child HOME=$HOME' >"$OUTFILE" 2>&1 </dev/null
    code=$?
    cat "$OUTFILE"
    printf '[exit %s]\n' "$code"
    must_exit 0
    must_lack "/nonexistent-planted-home"

    say "Run, allow for 15 minutes"
    act "Desktop: Allow for..., 15 minutes, leave Keep working after the vault locks empty, Allow for 15 minutes"
    expect "'Covered by a grant until' a clock time '(use 1 of 100)', then 'local'; exit 0"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 0
    must_have "Covered by a grant until"
    must_have "use 1 of 100"
    say "Same command again: covered, no prompt"
    expect "'(use 2 of 100)' with no card on the desktop; exit 0"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 0
    must_have "use 2 of 100"
    say "Different argument: asks again"
    act "Desktop: a card appears. Deny"
    expect "no 'Covered by a grant'; exit 4"
    runc "$cli" run -- /usr/bin/printenv DEMO_USER
    must_exit 4
    must_lack "Covered by a grant"

    say "A timed approval ended by moving its entry to another group"
    expect "the 15 minute approval from step 10 is still there: 'Covered by a grant', '(use 3 of 100)'; exit 0"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 0
    must_have "use 3 of 100"
    gate "in the entry list right-click Example Login, choose Move to group..., choose Choose where to move it on 'Move an entry that local access uses?', pick the Email group and confirm the move. The status line says Moved. Do not save and do not touch anything else"
    act "Desktop: a card appears for the same command. Deny"
    expect "a card, not 'Covered by a grant'; no output; exit 4"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 4
    must_lack "Covered by a grant"
    gate "open Local access, Activity, filter grant_ended: the newest row for this approval says entry_changed (Entry changed), and Active grants lists nothing"

    gate "pause local access"
    say "Run while paused"
    expect "'suspended'; no card; exit 3"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 3
    gate "resume local access"
    say "Run, allow for 4 hours and keep after lock"
    act "Desktop: Allow for..., 4 hours, tick Keep working after the vault locks, Allow for 4 hours"
    expect "'Covered by a grant until' and 'local'; exit 0"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 0
    must_have "Covered by a grant until"
    gate "lock the vault (Command-L). If it asks about unsaved changes, choose Save and lock"
    say "Approved command while the vault is locked"
    expect "'local' with no card; exit 0"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 0
    must_have "local"
    say "Different command while locked"
    expect "'locked' with no card; exit 3"
    runc "$cli" run -- /usr/bin/printenv DEMO_USER
    must_exit 3
    must_have "locked"
    say "Status while locked"
    expect "Vault locked; 'locked'; exit 3"
    runc "$cli" status
    must_exit 3
    gate "choose Stop all on the lock screen"
    say "Approved command after Stop all"
    expect "'locked' or 'OxideVault is not accepting requests'; no output; exit 3"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 3
    gate "unlock and, if the header reads Off for this vault, choose Enable local access"

    say "Not now, then the same request in the same folder"
    printf '   The second folder has its own template and is not added yet.\n'
    cd "$WORK/second" || exit 1
    act "Desktop: 'Add this project?' appears. Choose Not now"
    expect "setup ends within a few seconds: 'declined on the desktop; this folder can ask again in N s' with N between 1 and 30; exit 4"
    runc "$cli" setup
    must_exit 4
    must_have "declined on the desktop; this folder can ask again in"
    say "The same folder, run, during the quiet period"
    expect "the same message with a smaller wait, at once, with no card; exit 4"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 4
    must_have "declined on the desktop; this folder can ask again in"
    say "The same folder after the wait"
    printf '   Waiting 31 s.\n'
    sleep 31
    act "Desktop: the card appears again. Choose Not now"
    expect "the card shows again; setup ends with the declined message; exit 4"
    runc "$cli" setup
    must_exit 4
    must_have "declined on the desktop"
    cd "$HERE" || exit 1

    say "Quit ends timed approvals"
    act "Desktop: Allow for..., 15 minutes, leave Keep working after the vault locks empty, Allow for 15 minutes"
    expect "'Covered by a grant until' a clock time; exit 0"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 0
    must_have "Covered by a grant until"
    say "Covered again, before the quit"
    expect "'(use 2 of 100)'; exit 0"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 0
    must_have "use 2 of 100"
    gate "quit the desktop with Command-Q"
    say "After the quit"
    expect "'OxideVault is not accepting requests'; exit 3"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 3
    must_have "not accepting requests"
    printf '\n-- GATE: start the app again with this command in Terminal A, unlock it and choose Enable local access.\n'
    app_command
    printf '   Press Return here when done. '
    read -r _ || exit 1
    say "After the restart: asks again"
    act "Desktop: a card appears. Deny"
    expect "a card, not 'Covered by a grant'; exit 4"
    runc "$cli" run -- /usr/bin/printenv APP_MODE
    must_exit 4
    must_lack "Covered by a grant"
    gate "open Local access, Activity, filter grant_ended: the approval from before the quit says quit"

    if want "a fast user switch away and back (needs a second macOS account with Fast User Switching on)" "fast user switch"; then
        say "Fast user switch: approvals end and local access turns off"
        act "Desktop: Allow for..., 15 minutes, leave Keep working after the vault locks empty, Allow for 15 minutes"
        expect "'Covered by a grant until' a clock time; exit 0"
        runc "$cli" run -- /usr/bin/printenv APP_MODE
        must_exit 0
        must_have "Covered by a grant until"
        printf '\n-- GATE (needs a person): switch to the second account with Fast User Switching. In that\n'
        printf '   account stay at least 10 seconds (the recheck is every 2 seconds) and run\n'
        printf '   "stat -f %%Su /dev/console" in a terminal; note the answer. Then switch back and log in.\n'
        printf '   Do not press anything in the desktop window yet. Press Return here when you are back. '
        read -r _ || exit 1
        say "Status after the switch back"
        expect "'OxideVault is not accepting requests' and Desktop not reachable: local access is off; exit 3"
        runc "$cli" status
        must_exit 3
        must_have "not accepting requests"
        say "The approved command after the switch back"
        expect "'OxideVault is not accepting requests'; no output; exit 3"
        runc "$cli" run -- /usr/bin/printenv APP_MODE
        must_exit 3
        must_lack "Covered by a grant"
        gate "read the notice in the desktop window: 'Local access was turned off because another user took over this computer. Turn it on to use it again.' Unlock the vault if it is locked, then choose Turn on (Enable local access). Local access must not have reopened by itself"
        say "After Turn on: asks again"
        act "Desktop: a card appears. Deny"
        expect "a card, not 'Covered by a grant'; exit 4"
        runc "$cli" run -- /usr/bin/printenv APP_MODE
        must_exit 4
        must_lack "Covered by a grant"
        gate "open Local access, Activity, filter grant_ended: the approval says logout"
        printf '\n   If the result differs, record: the macOS version; the stat answer from the second\n'
        printf '   account; how long you stayed away; whether the notice showed; whether the command was\n'
        printf '   still covered or local access was still on after the switch back; and whether local\n'
        printf '   access reopened without Turn on. A switch that is not detected stays a stated limit.\n'
        printf '   Leave out values, tokens and codes.\n'
    fi

    if want "sleep past the end of a short timed approval (needs a person and a Mac that can sleep for 7 minutes)" "sleep"; then
        say "Sleep: the approval ends on time"
        act "Desktop: Allow for..., Custom..., 5, minutes, tick Keep working after the vault locks, Allow for 5 minutes"
        expect "'Covered by a grant until' a clock time; note it; exit 0"
        runc "$cli" run -- /usr/bin/printenv APP_MODE
        must_exit 0
        must_have "Covered by a grant until"
        say "Covered again, before the sleep"
        expect "'(use 2 of 100)'; exit 0"
        runc "$cli" run -- /usr/bin/printenv APP_MODE
        must_exit 0
        must_have "use 2 of 100"
        printf '\n-- GATE (needs a person): note the clock time. Put the Mac to sleep from the Apple menu and leave it\n'
        printf '   asleep for at least 7 minutes, so the approval ends while it sleeps. Wake it, log in if asked, and\n'
        printf '   press Return here. Do not touch the desktop window first. '
        read -r _ || exit 1
        say "After the wake"
        expect "not 'Covered by a grant': 'locked', 'OxideVault is not accepting requests' or a card; exit 3, or 4 if you Deny"
        runc "$cli" run -- /usr/bin/printenv APP_MODE
        must_lack "Covered by a grant"
        gate "unlock the vault if it is locked and choose Enable local access if asked. Then open Local access, Activity, filter grant_ended: the approval says lifetime, not locked"
        printf '\n   If the command was still covered after the end time, the clock did not count the sleep.\n'
        printf '   Record: the macOS version, the time the approval was to end, the time of the wake, the\n'
        printf '   length of the sleep and the Activity reason. Leave out values, tokens and codes.\n'
    fi

    gate "revoke this terminal on the Clients tab"
    say "Status after revoke"
    expect "This terminal not paired; 'unpaired'; exit 3"
    runc "$cli" status
    must_exit 3
    summary
}

# The line-by-line conversation with a browser step driver. The driver reads one step per line
# from a pipe and prints one line per step. The script sends the steps and waits for the
# reply, so a person only answers the gates.
driver_start() {
    # A run that was interrupted can leave its pipe behind.
    rm -f -- "$WORK/steps.in" "$WORK/steps.out"
    mkfifo "$WORK/steps.in" || die "cannot make the step pipe"
    : >"$WORK/steps.out"
    seen=0
    trap '' PIPE
    # A pairing code in a state line is hidden before the line is stored or shown.
    node "$ROOT/extensions/browser/tests/$1" "$BIN/oxidevault-native-host" "$WORK/profile" <"$WORK/steps.in" |
        awk '{ gsub(/"code":("[^"]*"|[0-9]+|null)/, "\"code\":\"hidden\""); print; fflush() }' >"$WORK/steps.out" &
    DRIVER=$!
    exec 3>"$WORK/steps.in"
}

driver_stop() {
    exec 3>&-
    waited=0
    while [ "$waited" -lt 100 ] && kill -0 "$DRIVER" 2>/dev/null; do
        sleep 0.2
        waited=$((waited + 1))
    done
    kill "$DRIVER" 2>/dev/null
    rm -f -- "$WORK/steps.in" "$WORK/steps.out"
}

# Wait for the next line the driver prints, for up to $1 seconds (default 120).
wait_reply() {
    ticks=$((${1:-120} * 5))
    waited=0
    while :; do
        lines=$(wc -l <"$WORK/steps.out" | tr -d ' ')
        if [ "$lines" -gt "$seen" ]; then
            seen=$((seen + 1))
            REPLY_LINE=$(sed -n "${seen}p" "$WORK/steps.out")
            return 0
        fi
        if ! kill -0 "$DRIVER" 2>/dev/null; then
            REPLY_LINE=""
            return 1
        fi
        [ "$waited" -ge "$ticks" ] && return 1
        sleep 0.2
        waited=$((waited + 1))
    done
}

# Send one step and print the driver's reply.
step() {
    printf '   > %s\n' "$1"
    printf '%s\n' "$1" >&3 || die "the step driver is gone"
    if ! wait_reply; then
        die "no reply to '$1' (the driver exited or timed out)"
    fi
    printf '   %s\n' "$REPLY_LINE"
    case $REPLY_LINE in
        error*) note_bad "the driver reported: $REPLY_LINE" ;;
    esac
}

# Poll the extension's state for up to $1 seconds until its phase is one of the rest.
expect_phase() {
    limit=$1
    shift
    elapsed=0
    while [ "$elapsed" -lt "$limit" ]; do
        printf 'state\n' >&3 || die "the step driver is gone"
        wait_reply 60 || die "no reply to 'state'"
        for phase in "$@"; do
            case $REPLY_LINE in
                *"\"phase\":\"$phase\""*)
                    printf '   %s\n' "$REPLY_LINE"
                    return 0
                    ;;
            esac
        done
        sleep 1
        elapsed=$((elapsed + 1))
    done
    note_bad "expected the phase to become one of: $* (last: $REPLY_LINE)"
    return 1
}

# The fields step prints booleans only.
expect_fields() {
    printf 'fields\n' >&3 || die "the step driver is gone"
    wait_reply 60 || die "no reply to 'fields'"
    printf '   %s\n' "$REPLY_LINE"
    case $REPLY_LINE in
        *"$1"*) printf '   check ok: %s\n' "$1" ;;
        *) note_bad "expected the fields line to contain $1" ;;
    esac
}

# Fire the toolbar action on the login page, then start a fill.
begin_fill() {
    step action
    step "click fill"
    expect_phase 20 desktop_approval
}

browser() {
    driver=$1
    shift
    need_workdir "${1:-}"
    need_bundle
    [ -x "$BIN/oxidevault-native-host" ] || die "no native host in the bundle: run '$SELF prepare'"
    [ -f "$APP/Contents/Resources/browser/manifest.json" ] || die "no extension in the bundle: run '$SELF prepare'"
    command -v node >/dev/null 2>&1 || die "node is not installed"
    command -v openssl >/dev/null 2>&1 || die "openssl is not installed (the login page needs it)"
    # The extension that is loaded is the one in the bundle, not a build in the working tree.
    OXIDEVAULT_TEST_BUNDLE="$APP"
    # A person answers the desktop, which takes longer than the drivers' default wait.
    OXIDEVAULT_WAIT_MS=180000
    OXIDEVAULT_SITE_PORT=$PORT
    # The drivers keep their own temporary folders below this one, so clean removes them.
    TMPDIR="$WORK"
    export OXIDEVAULT_TEST_BUNDLE OXIDEVAULT_WAIT_MS OXIDEVAULT_SITE_PORT TMPDIR
    case $driver in
        desktop-steps.mjs)
            CHROMIUM_HEADED=1
            export CHROMIUM_HEADED
            if [ -z "${CHROMIUM_EXECUTABLE:-}" ] && [ -x /Applications/Chromium.app/Contents/MacOS/Chromium ]; then
                CHROMIUM_EXECUTABLE=/Applications/Chromium.app/Contents/MacOS/Chromium
                export CHROMIUM_EXECUTABLE
            fi
            node -e '
                const { createRequire } = require("node:module");
                createRequire(process.argv[1])(process.env.PLAYWRIGHT_MODULE || "playwright");
            ' "$ROOT/extensions/browser/tests/browser-fixture.mjs" 2>/dev/null ||
                die "Playwright does not resolve: install it outside the repository and set PLAYWRIGHT_MODULE (see README.md)"
            [ -n "${CHROMIUM_EXECUTABLE:-}" ] || die "no Chromium-family browser found: set CHROMIUM_EXECUTABLE to its executable"
            ;;
        *)
            FIREFOX_HEADED=1
            export FIREFOX_HEADED
            ;;
    esac
    printf 'Browser scenarios through %s. The app must be running and unlocked on the copy from prepare.\n' "$driver"
    printf 'A card on the desktop waits 60 s for an answer.\n'
    gate "unlock, choose Enable local access, then New entry: title anything, user name synthetic-user, password synthetic-password (type them yourself; the script never types a password), URL https://127.0.0.1:$PORT/login. Save the entry and the vault. On the Browsers tab choose Register on this browser's row"
    driver_start "$driver"
    trap 'driver_stop' EXIT
    trap 'exit 1' INT TERM
    wait_reply 120 || die "the driver did not start: $REPLY_LINE"
    printf '   %s\n' "$REPLY_LINE"
    case $REPLY_LINE in
        origin*) ;;
        *) die "the driver did not start: $REPLY_LINE" ;;
    esac

    say "Pair, then Deny"
    printf '\n   The second tab of the test browser is the extension page. Bring it to the front to see the code.\n'
    gate "choose Pair browser"
    step "click pair"
    expect_phase 30 compare
    gate "compare the six digits in the browser's extension tab with the ones on the desktop; they must be identical"
    step "click confirm"
    act "Desktop: a pairing card appears. Deny"
    expect_phase 90 denied
    say "Pair, then approve"
    gate "choose Pair browser again"
    step "click pair"
    expect_phase 30 compare
    gate "compare the six digits again; they must be identical"
    step "click confirm"
    act "Desktop: a pairing card appears. Pair"
    expect_phase 90 paired
    say "Fill, then Deny"
    begin_fill
    act "Desktop: the fill card appears. Deny"
    expect_phase 90 denied
    expect_fields '"empty":true'
    say "Fill, then Allow once"
    begin_fill
    act "Desktop: the fill card appears. Choose the entry, then Allow once"
    expect_phase 90 filled
    expect_fields '"user":true,"password":true'
    say "Reload while the card waits"
    step reload
    begin_fill
    step reload
    expect_phase 30 document_changed cancelled_before_write cancelled
    gate "if a card is still showing, choose Deny"
    say "Navigate while the card waits"
    begin_fill
    step "goto /other"
    expect_phase 30 document_changed cancelled_before_write cancelled
    gate "if a card is still showing, choose Deny"
    say "Close the page while the card waits"
    begin_fill
    step close
    step open
    expect_phase 30 document_changed cancelled_before_write cancelled
    gate "if a card is still showing, choose Deny"
    say "Let the card expire"
    begin_fill
    act "Desktop: leave the card unanswered. It expires after about a minute"
    expect_phase 150 expired timeout
    say "Paused"
    gate "choose Pause"
    step action
    step "click fill"
    expect_phase 30 suspended disabled
    gate "choose Resume"
    say "Locked"
    gate "lock the vault (Command-L). If it asks about unsaved changes, choose Save and lock"
    step action
    step "click fill"
    expect_phase 30 locked unavailable native_unavailable
    gate "unlock the vault and choose Enable local access if asked"
    say "Revoked"
    gate "revoke the browser on the Clients tab"
    step action
    step "click fill"
    expect_phase 30 unpaired wrong_capability
    printf 'quit\n' >&3
    summary
}

clean() {
    [ -n "${1:-}" ] || die "name the folder printed by prepare"
    [ -d "$1" ] || die "no such folder: $1"
    dir=$(cd "$1" && pwd -P)
    base=$(cd "$BASE" && pwd -P)
    tmp=$(cd "${TMPDIR:-/tmp}" && pwd -P)
    case "$dir" in
        "$base"/?* | "$tmp"/?*) ;;
        *) die "refusing $dir: not under the temp folder" ;;
    esac
    [ -f "$dir/$MARKER" ] || die "refusing $dir: not made by prepare"
    rm -r -- "$dir" && printf 'removed %s\n' "$dir"
}

[ $# -ge 1 ] || {
    usage >&2
    exit 2
}
cmd=$1
shift
case "$cmd" in
    help | --help | -h) usage ;;
    check) check ;;
    prepare) prepare "$@" ;;
    cli) cli "$@" ;;
    chromium) browser desktop-steps.mjs "$@" ;;
    firefox) browser firefox-steps.mjs "$@" ;;
    clean) clean "$@" ;;
    *)
        usage >&2
        exit 2
        ;;
esac
