// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
// Typed envelopes for the browser role of the local access protocol, version 4. The native
// host accepts these operations only and relays them to the desktop unchanged.

/**
 * Version carried by every frame.
 */
export const VERSION = 4;

/** The desktop accepts 1 to 128 bytes of ASCII letters, digits and `.`, `+`, `-` or `_`. */
const BUILD_PATTERN = /^[A-Za-z0-9.+_-]{1,128}$/;

/** The identifier this extension reports in `authenticate`, from its manifest version. */
export function buildIdentifier(manifestVersion: unknown): string {
  const build = `extension-${String(manifestVersion)}`;
  return BUILD_PATTERN.test(build) ? build : "extension-unknown";
}

/** Which login fields a fill step shows. */
export type FillFields = "both" | "username" | "password";

export type FillOutcome = "filled" | "cancelled_before_write" | "unknown";

/** Fields of each request, without the envelope. */
export interface Operations {
  pair_begin: { role: "browser"; label: "firefox" | "chromium" };
  pair_confirm: { code: string };
  authenticate: { role: "browser"; bearer: string; build: string };
  prepare_fill: {
    tab_id: number;
    document_id: string;
    origin: string;
    action: string;
    nonce: string;
    fields: FillFields;
  };
  redeem_fill: { ticket: string };
  fill_ack: { ticket: string; receipt: "received"; outcome: FillOutcome };
}

/**
 * The success body of each operation. The transport guarantees an object and nothing more,
 * so every field is unknown until the caller has checked it.
 */
export interface Results {
  pair_begin: { code?: unknown };
  pair_confirm: { bearer?: unknown };
  /** Version 4 carries the desktop's build, which is neither stored nor shown. */
  authenticate: { build?: unknown };
  prepare_fill: { ticket?: unknown };
  redeem_fill: { username?: unknown; password?: unknown };
  fill_ack: Record<string, unknown>;
}

export type Op = keyof Operations;

export type RequestEnvelope<K extends Op = Op> = {
  v: typeof VERSION;
  id: string;
  op: K;
} & Operations[K];

export type ReplyEnvelope =
  | { v: typeof VERSION; id: string; ok: true; result: Record<string, unknown> }
  | { v: typeof VERSION; id: string; ok: false; code: unknown };

/** Failure codes the popup can explain. Any other code is reported as `native_error`. */
export const NATIVE_ERRORS: ReadonlySet<string> = new Set([
  "unsupported_version",
  "unpaired",
  "wrong_capability",
  "busy",
  "locked",
  "disabled",
  "suspended",
  "missing_binding",
  "denied",
  "cancelled",
  "expired",
  "unavailable",
  "delivery_unknown",
]);

// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
/** Accept only a well-formed reply in this protocol version. */
export function parseReply(value: unknown): ReplyEnvelope | null {
  if (typeof value !== "object" || value === null) return null;
  const reply = value as Record<string, unknown>;
  if (reply.v !== VERSION || typeof reply.id !== "string") return null;
  if (reply.ok === false)
    return { v: VERSION, id: reply.id, ok: false, code: reply.code };
  const result = reply.result;
  if (
    reply.ok !== true ||
    typeof result !== "object" ||
    result === null ||
    Array.isArray(result)
  )
    return null;
  return {
    v: VERSION,
    id: reply.id,
    ok: true,
    result: result as Record<string, unknown>,
  };
}

/** Messages from the popup to the background. */
export const POPUP_OPS = [
  // The first message of a popup that has just opened.
  "open",
  // The popup has drawn the outcome named by the message's `phase`.
  "seen",
  "state",
  "pair",
  "confirm",
  "fill",
  "forget",
  "cancel",
] as const;
export type PopupOp = (typeof POPUP_OPS)[number];

export interface PopupState {
  paired: boolean;
  phase: string;
  code?: string;
  /** Unix milliseconds when the wait for desktop approval began. Only in that phase. */
  since?: number;
}
