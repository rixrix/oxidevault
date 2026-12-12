// The popup's one state function. It maps what the background reported to the view the popup
// draws. It is pure: no browser API, no clock, no storage. The popup passes in the page it
// is looking at and the time now, and draws the result.
//
// Nothing here can show a login. The background reports a phase word and a pairing code, and
// the page's host name comes from the tab. No input carries a user name, a password or an
// entry title, so no view can contain one.
import type { PopupState } from "./protocol.ts";
import {
  ENTRIES,
  type Action,
  type Entry,
  type Tone,
} from "./messages.ts";

/** How long the desktop waits for an approval. */
export const APPROVAL_SECONDS = 60;

/** What the popup knows about the page it was opened on. */
export interface PageInfo {
  secure: boolean;
  /** Host and port, such as `127.0.0.1:8443`. Never a path or a query. */
  host: string;
}

export interface StateInput {
  /** The background's answer, or null when it did not answer. */
  report: PopupState | null;
  /** The active tab, or null when the popup cannot see it. */
  page: PageInfo | null;
  /** Unix milliseconds now, from the popup. */
  now: number;
  /** True when the pairing lives in session storage and ends with the browser. */
  session: boolean;
}

export interface Countdown {
  remaining: number;
  total: number;
  /** Such as `0:42 left`. */
  label: string;
}

export interface View {
  /** The named state. */
  id: string;
  badge: string;
  tone: Tone;
  heading: string;
  explanation: string;
  primary: Action;
  secondary: Action | null;
  hint: string;
  alert: boolean;
  /** Label and value rows. Only the page host. */
  rows: ReadonlyArray<readonly [string, string]>;
  /** The pairing code, only while comparing. */
  code: string | null;
  countdown: Countdown | null;
}

/** True when the phase has its own entry. The test uses this to find a code with none. */
export function isMapped(phase: string): boolean {
  return Object.hasOwn(ENTRIES, phase);
}

export function clock(seconds: number): string {
  const whole = Math.max(0, Math.ceil(seconds));
  return Math.floor(whole / 60) + ":" + String(whole % 60).padStart(2, "0");
}

function pick(input: StateInput): string {
  const report = input.report;
  if (!report) return "background_unavailable";
  const phase = report.phase;
  if (phase === "idle") {
    if (!report.paired) return "not_paired";
    return input.page && !input.page.secure ? "not_https" : "ready";
  }
  return isMapped(phase) ? phase : "unrecognised";
}

export function describe(input: StateInput): View {
  const id = pick(input);
  const entry: Entry = ENTRIES[id] ?? (ENTRIES["unrecognised"] as Entry);
  const paired = Boolean(input.report?.paired);
  const retry: Action = paired
    ? { label: "Try again", op: "fill", variant: "primary" }
    : { label: "Pair with desktop", op: "pair", variant: "primary" };
  const primary = entry.primary === "retry" ? retry : entry.primary;
  let explanation = entry.explanation;
  if (id === "paired" && input.session)
    explanation = "This browser is paired with OxideVault until it restarts.";
  const waiting = id === "desktop_approval";
  // The background reports when the wait began, so a reopened popup shows the real time left.
  const since = input.report?.since;
  const elapsed = since === undefined ? 0 : Math.max(0, (input.now - since) / 1000);
  const remaining = Math.max(0, APPROVAL_SECONDS - elapsed);
  const rows: Array<readonly [string, string]> = [];
  // The host is shown only where the request is about this page.
  if (input.page?.host && ["ready", "checking", "desktop_approval"].includes(id))
    rows.push(["Page", input.page.host]);
  return {
    id,
    badge: entry.badge,
    tone: entry.tone,
    heading: entry.heading,
    explanation,
    primary,
    secondary: entry.secondary ?? null,
    hint: entry.hint,
    alert: entry.alert === true,
    rows,
    code: id === "compare" ? (input.report?.code ?? null) : null,
    countdown: waiting
      ? {
          remaining,
          total: APPROVAL_SECONDS,
          label: clock(remaining) + " left",
        }
      : null,
  };
}
