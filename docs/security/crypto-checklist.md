# Checklist for changes that touch keys, saving or parsing

Apply this to any change in `credentials.rs`, `vault.rs`, `save.rs`, `guard.rs`, `settings.rs`, `totp.rs`, the importers, or a dependency version. If an answer is "no" or "not sure", stop and ask the maintainer.

## Cryptography

- [ ] No new cryptographic code: no hand-written ciphers, key derivation, MACs, padding or random number generation. Everything comes from the vault library or an established crate.
- [ ] No hard-coded keys, fixed salts, fixed IVs or reused nonces. Fresh random values come from the operating system through the library.
- [ ] Integrity is checked before decrypted data is used; a failed check is an error, never a warning.
- [ ] Secret comparisons do not leak through timing where an attacker could measure them.
- [ ] Key-derivation parameters are never lowered silently; any change to KDF, cipher or format version is visible to the user and covered by a test.

## Secrets

- [ ] Secrets are held in zeroising types and not cloned into plain `String` or `Vec<u8>` without need.
- [ ] No secret, and no vault field value, appears in an error message, log line, `Debug` output, panic message or test snapshot.
- [ ] Nothing decrypted is written to disk: no temp files, caches or crash reports. The only plain-text output is an export the user asked for and was warned about.

## Saving

- [ ] Every write goes through the verified atomic save; no direct writes to the vault path.
- [ ] The preservation check still runs before a vault becomes editable, and still refuses when data would be lost.
- [ ] Test that a failure before replacement preserves every original byte. For failures after replacement, check the file on disk and the recovery behavior.
- [ ] The changed-on-disk refusal still holds.

## Parsing untrusted input

- [ ] Sizes, counts and depth are bounded; declared sizes are not trusted.
- [ ] Malformed input gives an error, never a panic: no `unwrap`, unchecked indexing or unbounded recursion on input data.
- [ ] There is a test with damaged input for the new path.

## Compatibility

- [ ] The KeePassXC round trip (`scripts/check.sh --interop`) passes, and a vault written by this change opens in KeePassXC.
- [ ] Existing fixtures still open; nothing they contain is lost on save.

## Dependencies

- [ ] No new dependency without the maintainer's agreement; versions that touch cryptography or parsing stay pinned exactly.
- [ ] The dependency's licence is compatible with MIT and its changes since the pinned version have been read.
