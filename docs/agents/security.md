# Vault security and compatibility

- Use the [`keepass` crate](../../Cargo.toml) for KDBX parsing and writing and RustCrypto for cryptographic primitives. Do not implement cryptographic primitives in OxideVault.
- Vault writes must go through the [preservation guard](../../crates/oxidevault-core/src/guard.rs) and the atomic save path. Refuse the save if data cannot be preserved.
- Store secrets in `SecretString` or `Zeroizing`. A plain `String` containing a secret must stay within the call that needs it. Types holding secrets must redact them in `Debug` output. Omit field values from error messages and keep secrets out of logs and unencrypted temporary files.
- Review the [crypto checklist](../security/crypto-checklist.md) when changing key handling, saving, parsing, or a dependency version. Use the [threat model](../security/threat-model.md) to assess changes to trust boundaries or secret handling.
- Use [KeePassXC](https://github.com/keepassxreboot/keepassxc) as a read-only reference for compatibility behavior. The [blueprint](../specs/00-blueprint/blueprint.md) records the reference commit. Use a local checkout for source review and keep its code and assets out of OxideVault. Describe the relationship as KDBX compatibility.
