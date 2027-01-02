// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
// The only module that knows which browser the build targets.
//
// Background context: Chromium runs the background as a service worker and Firefox runs it
// as an event page. Both stop when idle and lose their globals, and both stay alive while a
// native port is open, so the background keeps no state that must outlive one pending action.
//
// Pair credential: Chromium keeps it in local extension storage restricted to trusted
// contexts. Firefox cannot restrict local storage, so the Firefox build keeps the credential
// in session storage. That area is held in memory, never written to the profile and not
// offered to content-script contexts. The cost is a new pairing after each browser restart.
import { browser } from "wxt/browser";

export const CLIENT_LABEL = import.meta.env.FIREFOX ? "firefox" : "chromium";

export const BACKGROUND: "service_worker" | "event_page" = import.meta.env
  .FIREFOX
  ? "event_page"
  : "service_worker";

/** Which storage area holds the pair credential in this build. */
export const CREDENTIAL_AREA: "local" | "session" = import.meta.env.FIREFOX
  ? "session"
  : "local";

export interface CredentialStore {
  get(key: string): Promise<Record<string, unknown>>;
  set(items: Record<string, unknown>): Promise<void>;
  remove(key: string): Promise<void>;
}

/**
 * Return the protected area for the pair credential. This rejects when the browser cannot
 * give the protection this build relies on. The caller then reports storage as unavailable.
 */
// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
export async function credentialStore(): Promise<CredentialStore> {
  if (import.meta.env.FIREFOX) {
    const session = browser.storage.session;
    if (!session) throw new Error("storage_unavailable");
    return session;
  }
  await browser.storage.local.setAccessLevel({
    accessLevel: "TRUSTED_CONTEXTS",
  });
  return browser.storage.local;
}
