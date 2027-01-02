---
afx: true
type: RES
status: Draft
owner: "@richard-sentino"
created_at: "2026-12-04T13:15:00.000Z"
updated_at: "2027-01-02T01:30:05.372Z"
tags: ["research", "totp", "passkeys"]
---

# TOTP support and passkey storage

## What 1.0.0 supports

The desktop can display, copy, add, edit and remove TOTP codes. The [entry editor](../../crates/oxidevault-app/src/entry_editor.rs) keeps passkey attributes out of the editable custom fields and carries them through ordinary edits. OxideVault does not register passkeys or sign in with them. [WebAuthn](https://www.w3.org/TR/webauthn-3/) requires a registration or authentication exchange with a relying party.

KeePassXC references are paths in the checkout at commit `2bc4c186808a877226d3ec5bc1ed247d0dccc70e`.

---

## Findings

### TOTP formats

#### How KeePassXC stores TOTP

| Format                        | Attributes                                                                                                                           | KeePassXC source                                                                            |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------- |
| KeePassXC default             | `otp` = `otpauth://totp/<issuer>:<user>?secret=…&period=…&digits=…&issuer=…` (optionally `algorithm=SHA256/SHA512`, `encoder=steam`) | `src/core/Totp.h` (`ATTRIBUTE_OTP`), `src/core/Totp.cpp` (`parseSettings`, `writeSettings`) |
| Legacy KeeOtp / old KeePassXC | `TOTP Seed` (base32 secret) + `TOTP Settings` (`period;digits` or `period;S` for Steam)                                              | `src/core/Totp.h` (`ATTRIBUTE_SEED`, `ATTRIBUTE_SETTINGS`)                                  |
| KeePass 2.x native            | `TimeOtp-Secret-Base32` (or `-Hex`/`-Base64`/plain), `TimeOtp-Length`, `TimeOtp-Period`, `TimeOtp-Algorithm`                         | `src/core/Totp.cpp` (`fromKeePass2Totp`)                                                    |
| Steam                         | 5 characters from `23456789BCDFGHJKMNPQRTVWXY`                                                                                       | `src/core/Totp.cpp` (`steamEncoder`)                                                        |

KeePassXC protects the `otp` attribute in memory. When it writes TOTP, it writes the `otp` URL form.

#### Read and edit behaviour

The [core implementation](../../crates/oxidevault-core/src/totp.rs) checks the legacy settings and seed first, then the `otp` URL, then KeePass 2 fields. Setting a code writes a protected `otp` URL and removes the legacy seed and settings. Removing a code clears those legacy attributes and `otp`. Both operations leave `TimeOtp-*` fields in place, so those fields can still supply a code.

The [core tests](../../crates/oxidevault-core/tests/totp.rs) cover time-based generation and editing. The [interoperability script](../../crates/oxidevault-core/tests/support/interop-roundtrip.sh) compares codes with KeePassXC for URL, legacy, KeePass 2 and Steam fixtures. [RFC 6238](https://www.rfc-editor.org/rfc/rfc6238) defines the time-based algorithm. Storage precedence is an application choice.

### Passkeys

#### How KeePassXC stores a passkey

One entry per passkey; attributes (names in `src/core/EntryAttributes.cpp`):

| Attribute                                      | Content                                             |
| ---------------------------------------------- | --------------------------------------------------- |
| `KPEX_PASSKEY_USERNAME`                        | WebAuthn user name                                  |
| `KPEX_PASSKEY_RELYING_PARTY`                   | RP ID (e.g. `example.com`)                          |
| `KPEX_PASSKEY_CREDENTIAL_ID`                   | Credential ID (base64url)                           |
| `KPEX_PASSKEY_USER_HANDLE`                     | User handle (base64url)                             |
| `KPEX_PASSKEY_PRIVATE_KEY_PEM`                 | PKCS#8 private key, PEM (protected)                 |
| `KPEX_PASSKEY_FLAG_BE`, `KPEX_PASSKEY_FLAG_BS` | Backup-eligible / backup-state flags                |
| `KPEX_PASSKEY_GENERATED_USER_ID`               | User ID KeePassXC generated when the site gave none |
| `KPXC_PASSKEY_USERNAME`                        | Older attribute name, still read                    |

Notes from `src/browser/BrowserPasskeys.cpp`: signature counter is always 0; flags UP and UV are set; algorithms chosen from the site's `pubKeyCredParams` (ES256, EdDSA, RS256 via `buildCredentialPrivateKey`).

The synthetic passkey entry exercises storage preservation. Keep a regression case that edits an unrelated field, saves, reopens and checks the passkey attributes without printing them. A future authentication decision would require separate evidence of registration and successful sign-in. The [browser preview](../../README.md#status-of-local-access) covers login fill.

The [original design comparison](https://github.com/rixrix/oxidevault/blob/v1.0.0/docs/research/res-totp-and-passkeys.md#options-for-oxidevault) records the browser and operating system options considered at the time. Neither option is part of 1.0.0.

## References

- [KeePassXC](https://github.com/keepassxreboot/keepassxc) at `2bc4c186808a877226d3ec5bc1ed247d0dccc70e` (source paths listed in each section above)
- [KeePassXC-Browser](https://github.com/keepassxreboot/keepassxc-browser) protocol documentation
- [RFC 6238](https://www.rfc-editor.org/rfc/rfc6238) (TOTP), [WebAuthn Level 3](https://www.w3.org/TR/webauthn-3/)
