# @see docs/specs/400-cli-and-terminal/spec.md [FR-5]
# @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
"""Child probe for the launch tests: values, terminal input and output, Ctrl-C, status.

    python3 terminal_child.py <record-dir> <KEY:sha256-hex | KEY:->...

Each KEY is compared with the SHA-256 of its value, or must be absent for `-`. The probe
reports through empty marker files in <record-dir>, one line on the terminal and its
exit status. It never prints or stores a value.

Exit status: 42 after Ctrl-C, 43 when its input ended first, 44 when no Ctrl-C arrived.
A failed check ends it with status 1 before `ready` exists.
"""

import hashlib
import os
import pathlib
import signal
import sys
import time

record = pathlib.Path(sys.argv[1])


def interrupted(_signal, _frame):
    (record / "interrupted").touch()
    sys.exit(42)


for pair in sys.argv[2:]:
    key, want = pair.split(":")
    if want == "-":
        assert key not in os.environ, key
    else:
        assert hashlib.sha256(os.environ[key].encode()).hexdigest() == want, key
assert sys.stdin.isatty() and sys.stdout.isatty() and sys.stderr.isatty()
# This process is in the terminal's foreground group, the one Ctrl-C signals.
assert os.tcgetpgrp(sys.stdin.fileno()) == os.getpgrp()

signal.signal(signal.SIGINT, interrupted)
(record / "ready").touch()
if input() != "terminal-line":
    sys.exit(43)
print("line-received", flush=True)
(record / "line").touch()
deadline = time.monotonic() + 20
while time.monotonic() < deadline:
    time.sleep(0.05)
sys.exit(44)
