---
afx: true
type: RES
status: Draft
owner: "@richard-sentino"
created_at: "2026-12-04T13:15:00.000Z"
updated_at: "2026-12-05T04:31:00.000Z"
tags: ["research", "totp", "passkeys"]
---

# TOTP and passkeys — plan for S2 and S3

## Context

Planned separately from Sprint 1. Nothing here is implemented yet beyond read-only badges in the entry detail view.
KeePassXC references are paths in the checkout at commit `2bc4c186808a877226d3ec5bc1ed247d0dccc70e`.

---

## Findings

### Part 1 — TOTP (Sprint 2)

#### How KeePassXC stores TOTP

| Format                        | Attributes                                                                                                                           | KeePassXC source                                                                            |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------- |
| KeePassXC default             | `otp` = `otpauth://totp/<issuer>:<user>?secret=…&period=…&digits=…&issuer=…` (optionally `algorithm=SHA256/SHA512`, `encoder=steam`) | `src/core/Totp.h` (`ATTRIBUTE_OTP`), `src/core/Totp.cpp` (`parseSettings`, `writeSettings`) |
| Legacy KeeOtp / old KeePassXC | `TOTP Seed` (base32 secret) + `TOTP Settings` (`period;digits` or `period;S` for Steam)                                              | `src/core/Totp.h` (`ATTRIBUTE_SEED`, `ATTRIBUTE_SETTINGS`)                                  |
| KeePass 2.x native            | `TimeOtp-Secret-Base32` (or `-Hex`/`-Base64`/plain), `TimeOtp-Length`, `TimeOtp-Period`, `TimeOtp-Algorithm`                         | `src/core/Totp.cpp` (`fromKeePass2Totp`)                                                    |
| Steam                         | 5 characters from `23456789BCDFGHJKMNPQRTVWXY`                                                                                       | `src/core/Totp.cpp` (`steamEncoder`)                                                        |

KeePassXC protects the `otp` attribute in memory. When it writes TOTP, it writes the `otp` URL form.

#### Scope

1. Read all three formats; show a live code with a countdown in the detail view; copy code (same clipboard auto-clear as passwords).
2. Then: add/edit TOTP, always writing the `otp` URL form (KeePassXC's default), keeping legacy attributes untouched unless the user converts.

#### Implementation notes

- HMAC-SHA1/256/512 from RustCrypto (`hmac`, `sha1`, `sha2`), or the `keepass` crate's `totp` feature (`src/db/otp.rs`, uses `totp-lite`). Evaluate the crate's parser against the formats above before relying on it; no hand-written HMAC.
- Codes computed in the core crate (`oxidevault-core::totp`), time injected for tests.

#### Proof for S2

- Unit tests with RFC 6238 test vectors (SHA1/256/512) and a Steam vector.
- Interop: for each fixture entry, the code from OxideVault equals `keepassxc-cli show -t` within the same 30-second step (script retries once if the step rolls over).
- Fixtures: `otp` URL (exists: "Untouched Entry"), legacy `TOTP Seed`/`TOTP Settings`, KeePass 2 `TimeOtp-*`, Steam.

### Part 2 — Passkeys (Sprint 3)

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

Sprint 1 already keeps these attributes intact on save (fixture entry "Passkey Storage Sample", checked by the interop script). **That is storage, not sign-in.** Nothing is proven about passkeys until a real site accepts a signature produced by OxideVault.

#### How a browser passkey request reaches KeePassXC on macOS

```text
Web page ─ navigator.credentials.create/get
   │  (KeePassXC-Browser extension content script replaces these calls)
   ▼
KeePassXC-Browser extension ─ native messaging (stdio JSON)
   ▼
keepassxc-proxy (native messaging host, registered by KeePassXC in each browser's NativeMessagingHosts dir)
   ▼  Unix socket: $TMPDIR/org.keepassxc.KeePassXC.BrowserServer   (src/browser/BrowserShared.cpp, localServerPath)
KeePassXC BrowserHost → BrowserAction
   actions: "change-public-keys", "associate", "get-logins", "get-totp",
            "passkeys-register", "passkeys-get"                     (src/browser/BrowserAction.cpp)
   messages after "change-public-keys" are encrypted with a NaCl box (X25519 + XSalsa20-Poly1305)
   ▼
BrowserPasskeys builds attestation (register) or assertion (get), stores/reads KPEX_PASSKEY_* attributes
```

The alternative, a macOS Credential Provider extension (AuthenticationServices passkey provider, macOS 14+), lets Safari and Chrome use the system passkey sheet without a browser extension. It needs a signed app extension, entitlements and an Apple Developer identity. Too much for the first proof; revisit after S3.

#### Options for OxideVault

| Option                                  | What it takes                                                                                                                                                                                                                                                                                    | Coexists with KeePassXC?                                                             |
| --------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------ |
| A. Speak the KeePassXC-Browser protocol | Clean-room implementation from the public protocol docs in the keepassxc-browser project (not KeePassXC code): socket server, NaCl box via a vetted crate (`crypto_box`), the six actions above, WebAuthn attestation/assertion building with `p256`/`ed25519-dalek`/`rsa` + `coset`/`ciborium`. | Only one app can own the socket. Quit KeePassXC while OxideVault serves the browser. |
| B. macOS Credential Provider extension  | Swift/ObjC app-extension shim, signing, notarisation.                                                                                                                                                                                                                                            | Yes, but different UX.                                                               |

**Recommendation:** A for the proof.

#### Next proof (definition of done for S3)

Run on one browser (Chrome or Firefox with the KeePassXC-Browser extension), on a throwaway test account, with a disposable vault:

1. **Register with KeePassXC, sign in with OxideVault.** Register a passkey on <https://webauthn.io> with a made-up username, using KeePassXC 2.8.0. Quit KeePassXC, start OxideVault on the same vault, sign in on webauthn.io. Pass = the site reports successful authentication.
2. **Register with OxideVault, sign in with KeePassXC.** Repeat in the other direction with a second made-up username.
3. **Same stored credential.** For both passkeys, `keepassxc-cli show --all` and OxideVault show the same credential ID and relying party; KeePassXC lists both under its passkeys view.
4. Optional second site: one real passkey-enabled site with a throwaway account (to be chosen), same two directions.

What doesn't count as passing: attributes existing in the vault, a generated key pair, or a locally verified signature without a relying party accepting it.

Out of scope for S3: mobile, sync, other OSes, Safari (needs option B), hardware-key attestation.

---

## Analysis

TOTP is self-contained: KeePassXC's three storage formats are documented above and codes can be checked against `keepassxc-cli show -t`. Passkeys are harder: storage compatibility is already in place, but sign-in needs a browser channel. Speaking the KeePassXC-Browser protocol reuses the existing extension; a macOS Credential Provider extension needs signing and a Swift shim.

---

## Recommendations

- S2: TOTP read and display first, then add/edit writing the `otp` URL form.
- S3: KeePassXC-Browser protocol (option A) for the first passkey proof.

---

## References

- [KeePassXC](https://github.com/keepassxreboot/keepassxc) at `2bc4c186808a877226d3ec5bc1ed247d0dccc70e` (source paths listed in each section above)
- [KeePassXC-Browser](https://github.com/keepassxreboot/keepassxc-browser) protocol documentation
- [RFC 6238](https://www.rfc-editor.org/rfc/rfc6238) (TOTP), [WebAuthn Level 3](https://www.w3.org/TR/webauthn-3/)

---

## Next Steps

- Scaffold sprint `totp` with the S2 proof above as its acceptance criteria.
- Scaffold sprint `passkeys-proof` with the S3 "Next proof" as its definition of done.
