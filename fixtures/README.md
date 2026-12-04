# Test fixtures

All fixtures are **synthetic**. They contain no real accounts, passwords, keys or personal data.

- Password for every `.kdbx` here: `ov-fixture-password` (public on purpose).
- `xml/interop-sample.xml` — source for `kdbx/interop-sample.kdbx`; edit this, then run `scripts/make-fixtures.sh`.
- `kdbx/interop-sample.kdbx` — KDBX 4.1 written by KeePassXC 2.8.0 (`keepassxc-cli import` + `attachment-import` + `add`).
- `kdbx/kdbx31-minimal.kdbx` — KDBX 3.1 written by `keepassxc-cli db-create`; OxideVault must open it read-only.

The TOTP secret `JBSWY3DPEHPK3PXP` is the common documentation example. Passkey attributes hold placeholder text, not a key.
