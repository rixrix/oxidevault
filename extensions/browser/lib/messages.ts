// Every sentence the popup can show, in one table. Each entry is a named state with a
// heading, one line of explanation, one primary action, an optional secondary action and a
// hint that names the next step. No entry holds a user name, a password or an entry title:
// those never reach the popup before an approved answer, and nothing here could carry them.
//
// Terms follow the desktop and the command line: Local access, Pair browser, login.

/** Operations the popup sends to the background, plus closing the popup itself. */
export type ActionOp =
  | "state"
  | "pair"
  | "confirm"
  | "fill"
  | "forget"
  | "cancel"
  | "close";

export type Variant = "primary" | "outline" | "destructive" | "ghost";
export type Tone = "neutral" | "success" | "warning" | "danger";

export interface Action {
  label: string;
  op: ActionOp;
  variant: Variant;
}

/** `retry` resolves to Fill this login when paired and to Pair with desktop when not. */
export type EntryAction = Action | "retry";

export interface Entry {
  badge: string;
  tone: Tone;
  heading: string;
  explanation: string;
  primary: EntryAction;
  secondary?: Action;
  hint: string;
  /** A blocking condition, shown as an alert as well as in the heading. */
  alert?: boolean;
}

const close: Action = { label: "Close", op: "close", variant: "primary" };
const cancel: Action = { label: "Cancel", op: "cancel", variant: "outline" };
const forget: Action = {
  label: "Forget this pairing",
  op: "forget",
  variant: "outline",
};
const pair: Action = {
  label: "Pair with desktop",
  op: "pair",
  variant: "primary",
};
const fill: Action = { label: "Fill this login", op: "fill", variant: "primary" };
const unlocking = "Open OxideVault › Local access if you are not sure what to do.";

const changed: Omit<Entry, "explanation"> = {
  badge: "Stopped",
  tone: "warning",
  heading: "The page changed, so nothing was filled",
  primary: "retry",
  hint: "Check that you are on the right page, then choose Fill this login again.",
  alert: true,
};

/** Named states, keyed by the phase the background reports. */
export const ENTRIES: Readonly<Record<string, Entry>> = {
  // Normal flow.
  not_paired: {
    badge: "Not paired",
    tone: "neutral",
    heading: "Not paired",
    explanation: "This browser is not paired with OxideVault yet.",
    primary: pair,
    hint: "First choose Pair browser in OxideVault › Local access.",
  },
  ready: {
    badge: "Ready",
    tone: "success",
    heading: "Ready to fill",
    explanation: "Ask OxideVault for the login this page needs.",
    primary: fill,
    secondary: forget,
    hint: "You choose the login and approve in OxideVault.",
  },
  pair_waiting: {
    badge: "Waiting",
    tone: "neutral",
    heading: "Waiting for OxideVault",
    explanation: "Waiting for the desktop pairing window.",
    primary: close,
    hint: "This takes a few seconds. You can close this window.",
  },
  compare: {
    badge: "Waiting",
    tone: "warning",
    heading: "Compare the code",
    explanation: "Is it the same in OxideVault?",
    primary: {
      label: "Codes match",
      op: "confirm",
      variant: "primary",
    },
    secondary: cancel,
    hint: "Confirm only if both codes are identical.",
  },
  paired: {
    badge: "Paired",
    tone: "success",
    heading: "Paired",
    explanation: "This browser is paired with OxideVault.",
    primary: close,
    hint: "On a login page, open this popup and choose Fill this login.",
  },
  checking: {
    badge: "Waiting",
    tone: "neutral",
    heading: "Checking this page",
    explanation: "Looking for one login form on this page.",
    primary: cancel,
    hint: "Keep this page visible.",
  },
  desktop_approval: {
    badge: "Waiting",
    tone: "warning",
    heading: "Waiting for approval",
    explanation: "Choose the login in OxideVault.",
    primary: cancel,
    hint: "Keep this page visible. You can close this window; the request stays open.",
  },
  finishing: {
    badge: "Waiting",
    tone: "neutral",
    heading: "Filling the login",
    explanation: "Completing the approved fill.",
    primary: close,
    hint: "This takes a moment. Nothing is sent from the page.",
  },
  filled: {
    badge: "Filled",
    tone: "success",
    heading: "Filled",
    explanation: "User name and password were filled. Nothing was sent.",
    primary: close,
    hint: "Check the page, then submit the form yourself.",
  },
  // The page.
  no_form: {
    badge: "Stopped",
    tone: "warning",
    heading: "No login form on this page",
    explanation:
      "This page needs one visible login form with a user name and a password.",
    primary: "retry",
    hint: "Open the login page, then choose Fill this login.",
    alert: true,
  },
  not_https: {
    badge: "Stopped",
    tone: "warning",
    heading: "This page is not HTTPS",
    explanation: "OxideVault fills logins on HTTPS pages only.",
    primary: close,
    hint: "Open the HTTPS login page, then open this popup again.",
    alert: true,
  },
  cancelled_before_write: {
    ...changed,
    explanation: "The page changed before the login was written.",
  },
  document_changed: {
    ...changed,
    explanation: "The login form changed while you were approving.",
  },
  wrong_origin: {
    ...changed,
    explanation: "The page is no longer the site you approved.",
  },
  injection_failed: {
    badge: "Stopped",
    tone: "warning",
    heading: "This page cannot be read",
    explanation: "The extension could not look at this page.",
    primary: "retry",
    hint: "Reload the page and try again. Some pages block extensions.",
    alert: true,
  },
  unsupported_browser: {
    badge: "Stopped",
    tone: "warning",
    heading: "This browser is too old",
    explanation: "This browser cannot limit a fill to one page.",
    primary: close,
    hint: "Update the browser, then open this popup again.",
    alert: true,
  },
  // Delivery.
  unknown: {
    badge: "Check",
    tone: "danger",
    heading: "Check the page",
    explanation: "The page may have received the login.",
    primary: close,
    hint: "Look at the page before you try again.",
    alert: true,
  },
  delivery_unknown: {
    badge: "Check",
    tone: "danger",
    heading: "Delivery not confirmed",
    explanation: "OxideVault could not confirm that the login reached the page.",
    primary: close,
    hint: "Look at the page before you try again.",
    alert: true,
  },
  // The desktop.
  denied: {
    badge: "Denied",
    tone: "danger",
    heading: "Denied",
    explanation: "OxideVault declined the request. Nothing was shared with this browser.",
    primary: "retry",
    hint: "Ask again if you want to try once more.",
  },
  expired: {
    badge: "Expired",
    tone: "warning",
    heading: "Expired",
    explanation: "The request was not approved in time.",
    primary: "retry",
    hint: "Approve in OxideVault within 60 seconds.",
  },
  timeout: {
    badge: "Expired",
    tone: "warning",
    heading: "Expired",
    explanation: "OxideVault did not answer in time.",
    primary: "retry",
    hint: "Check that OxideVault is open, then try again.",
  },
  cancelled: {
    badge: "Cancelled",
    tone: "neutral",
    heading: "Cancelled",
    explanation: "The request was cancelled. Nothing was filled.",
    primary: "retry",
    hint: "Choose Fill this login when you are ready.",
  },
  busy: {
    badge: "Busy",
    tone: "warning",
    heading: "OxideVault is busy",
    explanation: "Another request is waiting for approval.",
    primary: "retry",
    hint: "Answer or cancel it in OxideVault, then try again.",
  },
  locked: {
    badge: "Locked",
    tone: "warning",
    heading: "Desktop locked",
    explanation: "The vault in OxideVault is locked.",
    primary: "retry",
    hint: "Unlock the vault in OxideVault, then try again.",
    alert: true,
  },
  disabled: {
    badge: "Off",
    tone: "warning",
    heading: "Local access is off",
    explanation: "OxideVault is not accepting requests from this browser.",
    primary: "retry",
    hint: "Turn on Local access in OxideVault › Local access, then try again.",
    alert: true,
  },
  suspended: {
    badge: "Paused",
    tone: "warning",
    heading: "Local access is paused",
    explanation: "Local access is paused, or stopped after inactivity.",
    primary: "retry",
    hint: "Resume Local access in OxideVault, then try again.",
    alert: true,
  },
  unavailable: {
    badge: "Not connected",
    tone: "danger",
    heading: "Not connected",
    explanation: "OxideVault is not running, its vault is locked, or local access is off.",
    primary: "retry",
    hint: "Open OxideVault, unlock the vault and turn on Local access, then try again.",
    alert: true,
  },
  native_unavailable: {
    badge: "Not connected",
    tone: "danger",
    heading: "Browser helper missing",
    explanation: "This browser could not reach the OxideVault helper.",
    primary: "retry",
    hint: "In OxideVault › Local access, register or repair the browser connection.",
    alert: true,
  },
  missing_binding: {
    badge: "No login",
    tone: "warning",
    heading: "No login for this site",
    explanation: "OxideVault has no login set up for this site.",
    primary: close,
    hint: "Set one up in OxideVault › Local access, then try again.",
  },
  unsupported_version: {
    badge: "Update",
    tone: "danger",
    heading: "Update needed",
    explanation: "This extension and OxideVault use different versions.",
    primary: close,
    hint: "Update both to the same release, then try again.",
    alert: true,
  },
  unpaired: {
    badge: "Not paired",
    tone: "warning",
    heading: "Pairing not recognised",
    explanation: "OxideVault no longer knows this browser.",
    primary: { ...forget, variant: "primary" },
    hint: "After this, choose Pair browser in OxideVault › Local access.",
    alert: true,
  },
  wrong_capability: {
    badge: "Not paired",
    tone: "warning",
    heading: "Pairing cannot be used",
    explanation: "OxideVault does not accept this pairing for a browser.",
    primary: { ...forget, variant: "primary" },
    hint: "After this, choose Pair browser in OxideVault › Local access.",
    alert: true,
  },
  native_error: {
    badge: "Error",
    tone: "danger",
    heading: "OxideVault refused the request",
    explanation: "The desktop gave an answer this extension does not know.",
    primary: "retry",
    hint: "Update the extension and OxideVault. " + unlocking,
    alert: true,
  },
  invalid_response: {
    badge: "Error",
    tone: "danger",
    heading: "Unexpected answer",
    explanation: "The browser helper sent an answer this extension rejected.",
    primary: "retry",
    hint: "Update the extension and OxideVault. " + unlocking,
    alert: true,
  },
  // Pairing and storage.
  forgotten: {
    badge: "Not paired",
    tone: "neutral",
    heading: "Pairing removed",
    explanation: "This browser profile no longer holds a pairing.",
    primary: pair,
    hint: "Also revoke the browser in OxideVault › Local access.",
  },
  already_paired: {
    badge: "Paired",
    tone: "neutral",
    heading: "Already paired",
    explanation: "This browser profile is already paired.",
    primary: close,
    hint: "Open a login page and choose Fill this login.",
  },
  storage_unavailable: {
    badge: "Error",
    tone: "danger",
    heading: "Storage unavailable",
    explanation: "The browser could not open protected extension storage.",
    primary: "retry",
    hint: "Restart the browser or update it, then try again.",
    alert: true,
  },
  // The popup's own states.
  background_unavailable: {
    badge: "Error",
    tone: "danger",
    heading: "Extension not responding",
    explanation: "The extension background did not answer.",
    primary: { label: "Try again", op: "state", variant: "primary" },
    hint: "Close this window and open OxideVault in the toolbar again.",
    alert: true,
  },
  unrecognised: {
    badge: "Error",
    tone: "danger",
    heading: "Something went wrong",
    explanation: "OxideVault could not complete the request.",
    primary: "retry",
    hint: "Try again. If it repeats, open OxideVault › Local access.",
    alert: true,
  },
};
