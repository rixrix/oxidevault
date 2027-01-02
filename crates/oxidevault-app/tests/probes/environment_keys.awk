# @see docs/specs/400-cli-and-terminal/spec.md [FR-5]
# @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
# Child probe for the launch tests. Run it directly, without a shell, because a shell
# adds variables of its own:
#
#   /usr/bin/awk -f environment_keys.awk <key-file> <expected-search-path>
#
# It writes the name of every environment variable it received to <key-file>, one per
# line, and never a value. The exit status is 31 when PATH equals the second argument
# and 32 when it does not.
BEGIN {
    for (key in ENVIRON) {
        print key > ARGV[1]
    }
    close(ARGV[1])
    exit (ENVIRON["PATH"] == ARGV[2]) ? 31 : 32
}
