#!/bin/sh
# @see docs/specs/400-cli-and-terminal/spec.md [FR-5]
# @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
# Caller probe for the launch tests. It stands for the shell a person runs the terminal
# client from:
#
#   /bin/sh caller.sh <record-dir> <command> [args...]
#
# It records the names of its own environment variables before and after the command,
# writes `caller-unchanged` when the names and values are the same afterwards, and exits
# with the command's status. It never writes a value.
record=$1
shift
# Ctrl-C belongs to the command. This shell keeps running to record the result.
trap : INT
/usr/bin/env | /usr/bin/cut -d= -f1 | /usr/bin/sort >"$record/caller-keys-before"
before=$(/usr/bin/env | /usr/bin/shasum -a 256)
"$@"
status=$?
after=$(/usr/bin/env | /usr/bin/shasum -a 256)
/usr/bin/env | /usr/bin/cut -d= -f1 | /usr/bin/sort >"$record/caller-keys-after"
if test "$before" = "$after"; then
    : >"$record/caller-unchanged"
fi
exit "$status"
