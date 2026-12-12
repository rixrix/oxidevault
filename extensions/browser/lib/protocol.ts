// Typed envelopes for the browser role of the local access protocol, version 3. The native
// host accepts these operations only and relays them to the desktop unchanged.

export const VERSION = 3;

export type FillOutcome = "filled" | "cancelled_before_write" | "unknown";

/** Fields of each request, without the envelope. */
export interface Operations {
  pair_begin: { role: "browser" };
  pair_confirm: { code: string };
  authenticate: { role: "browser"; bearer: string };
  prepare_fill: {
    tab_id: number;
    document_id: string;
    origin: string;
    action: string;
    nonce: string;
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
  authenticate: Record<string, unknown>;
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
