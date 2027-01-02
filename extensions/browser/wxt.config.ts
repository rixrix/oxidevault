// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
import { defineConfig } from "wxt";

// The build runs in Node. Declare the one global it reads instead of adding a types package.
declare const process: { env: Record<string, string | undefined> };

// The Chromium identifier is derived from this public key. The desktop's native host
// registration names that identifier, so the key must not change.
const CHROMIUM_KEY =
  "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAwgX+zIU52+sJGqpYsW/oq5AO1fkkh/JbfHgQ3wV97uCi3WSw5Fn44frz0nGCPFr/RRvykN1Rdp+pEkZhuI5d5bcEPPqHnQJXLjDssXmymuc4CEkVmOQD58SBv0qDNGCz2K6VgC1T44/SwHIbnrLqhPxmoO+yykgi40CjmBQa/VGlw/LkPPLjVaCLX8Hu1CysXDWNIFtVfny8jQzl38xMPquVcJW1uG7rugcn0jA8VuF2kbD+rUbhKPxIwQcV9XXzck/SRMqf1ZHJSDvGFL6NoEQ0PrgsMfR0qAtSmbRsmZ/OuIEYBGpoN3lSAAYOnK7GFqlppzhrYzoy11QFE5ogkwIDAQAB";
// Firefox identifies the add-on by this fixed identifier. The native host and the desktop
// registration compare against the same string.
const GECKO_ID = "browser@oxidevault.dev";
// Extension pages load packaged scripts and styles only.
const PAGE_POLICY =
  "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

// Generated from the desktop's icon source by scripts/make-icons.mjs and committed.
const ICONS = {
  16: "icons/16.png",
  32: "icons/32.png",
  48: "icons/48.png",
  128: "icons/128.png",
};

export default defineConfig({
  // The check script builds twice into separate directories and compares them.
  outDir: process.env.OXIDEVAULT_EXTENSION_OUT || ".output",
  imports: false,
  // The popup has one script. Leave out the preload helper, which can fetch.
  vite: () => ({ build: { modulePreload: false } }),
  manifest: ({ browser }) => ({
    name: "OxideVault",
    description: "Fill a login from your desktop vault after approval.",
    permissions: ["activeTab", "scripting", "nativeMessaging", "storage", "contextMenus"],
    commands: {
      _execute_action: { suggested_key: { default: "Alt+Shift+O" } },
      fill: { suggested_key: { default: "Alt+Shift+F" }, description: "Fill this login with OxideVault" },
    },
    icons: ICONS,
    action: { default_title: "OxideVault", default_icon: ICONS },
    content_security_policy: { extension_pages: PAGE_POLICY },
    ...(browser === "firefox"
      ? {
          browser_specific_settings: {
            gecko: {
              id: GECKO_ID,
              strict_min_version: "153.0",
              data_collection_permissions: { required: ["none"] },
            },
          },
        }
      : { key: CHROMIUM_KEY, minimum_chrome_version: "106" }),
  }),
});
