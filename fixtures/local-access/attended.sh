#!/bin/sh
# Single entry point for the attended local-access run against the bundled development app.
# It prints commands, step names and exit codes. It never prints a vault value, a token or a
# pairing code. Use synthetic data only. See README.md in this folder.
#
#   attended.sh prepare            build the bundle, make a throwaway folder, print the app command
#   attended.sh cli <workdir>      the 18-step terminal walkthrough, with gates for the person
#   attended.sh chromium <workdir> step driver for the Chromium-family browser extension
#   attended.sh firefox <workdir>  step driver for the Firefox extension
#   attended.sh clean <workdir>    remove a folder made by prepare
set -u

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
BUNDLE_DIR="$ROOT/target/attended"
APP="$BUNDLE_DIR/OxideVault.app"
BIN="$APP/Contents/MacOS"
MARKER=.oxidevault-attended
PORT=${OXIDEVAULT_SITE_PORT:-52819}

die() {
    printf 'attended.sh: %s\n' "$1" >&2
    exit 1
}

usage() {
    sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
}

# The folder must exist and carry the marker that prepare writes.
need_workdir() {
    [ -n "${1:-}" ] || die "name the folder printed by prepare"
    [ -d "$1" ] || die "no such folder: $1"
    [ -f "$1/$MARKER" ] || die "not a folder made by prepare: $1"
    WORK=$(cd "$1" && pwd -P)
}

need_bundle() {
    [ -x "$BIN/oxidevault-cli" ] || die "no bundle yet: run '$0 prepare' first"
}

prepare() {
    cd "$ROOT" || exit 1
    CARGO_TARGET_DIR="$ROOT/target" "$ROOT/scripts/mac-bundle.rs" dev "$BUNDLE_DIR" || die "bundle build failed"
    base=${TMPDIR:-/tmp}
    WORK=$(mktemp -d "${base%/}/oxidevault-attended.XXXXXX") || die "cannot make a working folder"
    WORK=$(cd "$WORK" && pwd -P)
    : >"$WORK/$MARKER"
    mkdir -p "$WORK/profile" "$WORK/home" "$WORK/second"
    cp "$ROOT/fixtures/kdbx/interop-sample.kdbx" "$WORK/vault.kdbx" || die "cannot copy the sample vault"
    printf '\nStart the app on the copy (the sample vault password is in fixtures/README.md):\n\n'
    printf '  env OXIDEVAULT_ACCESS_DIR=%s HOME=%s CFFIXED_USER_HOME=%s \\\n' "$WORK/profile" "$WORK/home" "$WORK/home"
    printf '    %s/OxideVault %s\n' "$BIN" "$WORK/vault.kdbx"
    printf '\nThen, in other terminals:\n'
    printf '  %s cli %s\n' "$0" "$WORK"
    printf '  %s chromium %s\n' "$0" "$WORK"
    printf '  %s firefox %s\n' "$0" "$WORK"
    printf '  %s clean %s\n' "$0" "$WORK"
    printf '\nWorking folder: %s\n' "$WORK"
}

gate() {
    printf '\n-- GATE: on the desktop, %s.\n   Press Return here when done. ' "$1"
    read -r _ || exit 1
}

step=0
say() {
    step=$((step + 1))
    printf '\n== %s. %s\n' "$step" "$1"
}

# Print the command, run it, print the exit status.
run() {
    printf '$ %s\n' "$*"
    "$@"
    code=$?
    printf '[exit %s]\n' "$code"
}

cli() {
    need_workdir "${1:-}"
    need_bundle
    OXIDEVAULT_ACCESS_DIR="$WORK/profile"
    OXIDEVAULT_CLIENT=demo-terminal
    export OXIDEVAULT_ACCESS_DIR OXIDEVAULT_CLIENT
    PATH="$BIN:$PATH"
    export PATH
    cd "$HERE" || exit 1
    cli=oxidevault-cli
    printf 'Terminal walkthrough. The app must be running and unlocked on the copy from prepare.\n'

    say "Status before pairing"
    run $cli status
    say "Setup: pair this terminal and add the project (compare the code with the desktop, then type it here)"
    printf '$ %s setup\n' "$cli"
    $cli setup
    printf '[exit %s]\n' "$?"
    gate "bind the three aliases demo_user, demo_value and mail_value"
    say "Status"
    run $cli status
    say "Status as JSON"
    run $cli status --json
    say "Offline template check"
    run $cli check --offline
    say "Projects of this vault"
    run $cli projects
    say "Run, approve once"
    run $cli run -- /usr/bin/printenv APP_MODE
    say "Run, deny"
    run $cli run -- /usr/bin/printenv APP_MODE
    say "Run with a planted HOME: the child must get the real one"
    printf '$ HOME=/nonexistent-planted-home %s run -- /bin/sh -c %s\n' "$cli" "'echo child HOME=\$HOME'"
    # shellcheck disable=SC2016 # the child shell expands HOME, not this one
    HOME=/nonexistent-planted-home $cli run -- /bin/sh -c 'echo child HOME=$HOME'
    printf '[exit %s]\n' "$?"
    say "Run, allow for 15 minutes and keep after lock"
    run $cli run -- /usr/bin/printenv APP_MODE
    say "Same command again: covered, no prompt"
    run $cli run -- /usr/bin/printenv APP_MODE
    say "Different argument: asks again (deny)"
    run $cli run -- /usr/bin/printenv DEMO_USER
    gate "pause local access"
    say "Run while paused"
    run $cli run -- /usr/bin/printenv APP_MODE
    gate "resume local access, allow for 15 minutes again with keep-after-lock ticked, then lock the vault"
    say "Approved command while the vault is locked"
    run $cli run -- /usr/bin/printenv APP_MODE
    say "Different command while locked"
    run $cli run -- /usr/bin/printenv DEMO_USER
    say "Status while locked"
    run $cli status
    gate "choose Stop all on the lock screen"
    say "Approved command after Stop all"
    run $cli run -- /usr/bin/printenv APP_MODE
    gate "unlock, enable local access, then revoke this terminal on the Clients tab"
    say "Status after revoke"
    run $cli status
    printf '\n== done\n'
}

browser() {
    driver=$1
    shift
    need_workdir "${1:-}"
    need_bundle
    [ -x "$BIN/oxidevault-native-host" ] || die "no native host in the bundle: run '$0 prepare'"
    cat <<EOF
Before the first step, in the desktop: unlock, enable local access, press New entry and
give it the URL https://127.0.0.1:$PORT/login with a made-up user name and password (type
them yourself), save, then register the browser on the Browser tab and choose Pair browser.

Scenario order:
  1. pair deny         action, click pair, compare codes, click confirm, then Deny on the desktop
  2. pair allow        the same, then Allow once
  3. fill deny         action, then Deny the fill request
  4. fill allow        action, then choose the entry and Allow once; fields shows both true
  5. while waiting     action, then reload / goto /other / close / open, and answer on the desktop
  6. expiry            action, then leave the card unanswered until it expires
  7. paused            pause local access, then action
  8. locked            lock the vault, then action
  9. revoked           revoke the browser on the desktop, then action

Steps (one per line):
  action  click <op>  fire <op>  state  fields  reload  goto <path>  close  open
  shot <file>  popshot <file>  quit

EOF
    OXIDEVAULT_SITE_PORT=$PORT exec node "$ROOT/extensions/browser/tests/$driver" \
        "$BIN/oxidevault-native-host" "$WORK/profile"
}

clean() {
    [ -n "${1:-}" ] || die "name the folder printed by prepare"
    [ -d "$1" ] || die "no such folder: $1"
    dir=$(cd "$1" && pwd -P)
    base=$(cd "${TMPDIR:-/tmp}" && pwd -P)
    case "$dir" in
        "$base"/?*) ;;
        *) die "refusing $dir: not under the temp folder" ;;
    esac
    [ -f "$dir/$MARKER" ] || die "refusing $dir: not made by prepare"
    rm -r -- "$dir" && printf 'removed %s\n' "$dir"
}

[ $# -ge 1 ] || usage
cmd=$1
shift
case "$cmd" in
    prepare) prepare ;;
    cli) cli "$@" ;;
    chromium) CHROMIUM_HEADED=1 browser desktop-steps.mjs "$@" ;;
    firefox) FIREFOX_HEADED=1 browser firefox-steps.mjs "$@" ;;
    clean) clean "$@" ;;
    *) usage ;;
esac
