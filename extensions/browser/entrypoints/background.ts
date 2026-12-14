import { browser } from "wxt/browser";
import { defineBackground } from "wxt/utils/define-background";
import {
  visitLoginForm,
  type FormLogin,
  type FormReply,
  type FormStep,
} from "../lib/form";
import { openHost, type Host } from "../lib/native";
import { credentialStore } from "../lib/platform";
import {
  POPUP_OPS,
  buildIdentifier,
  type FillOutcome,
  type PopupOp,
  type PopupState,
} from "../lib/protocol";

interface Operation {
  phase: string;
  host: Host;
  code?: string;
  approvalSince?: number;
  /** The tab and window a fill was prepared in, watched while the desktop decides. */
  tabId?: number;
  windowId?: number;
  timer?: ReturnType<typeof setTimeout>;
}

type Target =
  | { tabId: number; frameIds: number[] }
  | { tabId: number; documentIds: string[] };

interface Injection {
  frameId?: number;
  documentId?: string;
  result?: FormReply;
  error?: unknown;
}

// A stopped background loses these. An open native port keeps it running for one action.
let operation: Operation | undefined;
let last = "idle";
// True once a popup has drawn the outcome in `last`. An answer alone does not count: the
// browser can close the popup before it draws.
let shown = false;

const validBearer = (value: unknown): value is string =>
  typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
const reason = (error: unknown): string =>
  error instanceof Error ? error.message : "unknown";
const isPopupOp = (value: unknown): value is PopupOp =>
  typeof value === "string" && (POPUP_OPS as readonly string[]).includes(value);

function secureAddress(url: string | undefined): URL | null {
  if (!url || !URL.canParse(url)) return null;
  const address = new URL(url);
  return address.protocol === "https:" ? address : null;
}

async function activeTab() {
  return (await browser.tabs.query({ active: true, lastFocusedWindow: true }))[0];
}

async function bearer(): Promise<string | null> {
  const { pairBearer } = await (await credentialStore()).get("pairBearer");
  return validBearer(pairBearer) ? pairBearer : null;
}

function begin(phase: string): Operation {
  if (operation) throw new Error("busy");
  let host: Host;
  try {
    host = openHost();
  } catch {
    last = "native_unavailable";
    throw new Error(last);
  }
  const ctx: Operation = { phase, host };
  operation = ctx;
  last = "idle";
  return ctx;
}

function end(ctx: Operation, status: string): void {
  if (operation !== ctx) return;
  clearTimeout(ctx.timer);
  operation = undefined;
  last = status;
  shown = false;
  ctx.host.close();
}

async function state(): Promise<PopupState> {
  return {
    paired: Boolean(await bearer()),
    phase: operation?.phase || last,
    code: operation?.code,
    ...(operation?.phase === "desktop_approval" && operation.approvalSince !== undefined
      ? { since: operation.approvalSince }
      : {}),
  };
}

async function pair(): Promise<void> {
  const ctx = begin("pair_waiting");
  try {
    if (await bearer()) throw new Error("already_paired");
    const { code } = await ctx.host.request("pair_begin", { role: "browser" });
    if (typeof code !== "string" || !/^\d{6}$/.test(code))
      throw new Error("invalid_response");
    ctx.code = code;
    ctx.phase = "compare";
    ctx.timer = setTimeout(() => end(ctx, "expired"), 120_000);
  } catch (error) {
    end(ctx, reason(error));
  }
}

async function confirm(): Promise<void> {
  const ctx = operation;
  if (ctx?.phase !== "compare" || ctx.code === undefined) return;
  ctx.phase = "pair_waiting";
  try {
    const auth = await ctx.host.request("pair_confirm", { code: ctx.code });
    if (operation !== ctx) return;
    if (!validBearer(auth.bearer)) throw new Error("invalid_response");
    const store = await credentialStore();
    if (operation !== ctx) return;
    await store.set({ pairBearer: auth.bearer });
    end(ctx, "paired");
  } catch (error) {
    end(ctx, reason(error));
  }
}

async function inject(
  target: Target,
  step: FormStep,
  nonce: string,
  origin: string,
  login: FormLogin | null = null,
): Promise<Injection | undefined> {
  const results = (await browser.scripting.executeScript({
    target,
    world: "ISOLATED",
    func: visitLoginForm,
    args: [step, nonce, origin, login],
  })) as Injection[];
  const first = results[0];
  // One browser reports a failed injection as a result with an error instead of rejecting.
  if (first && first.error !== undefined) throw new Error("injection_failed");
  return first;
}

async function fill(): Promise<void> {
  const ctx = begin("checking");
  let redeemSent = false;
  try {
    const credential = await bearer();
    if (!credential) throw new Error("unpaired");
    const tab = await activeTab();
    const tabId = tab?.id;
    const address = secureAddress(tab?.url);
    if (tabId === undefined || !address) throw new Error("not_https");
    const origin = address.origin;
    ctx.tabId = tabId;
    ctx.windowId = tab?.windowId;
    const nonce = crypto.randomUUID();
    const probe = await inject(
      { tabId, frameIds: [0] },
      "prepare",
      nonce,
      origin,
    );
    const prepared = probe?.result;
    if (
      probe?.frameId !== 0 ||
      typeof prepared !== "object" ||
      !prepared.action
    )
      throw new Error("no_form");
    // Every later step targets this one document. A browser that cannot name the document
    // cannot give that guarantee, so the fill is refused.
    const documentId = probe.documentId;
    if (typeof documentId !== "string" || documentId.length === 0)
      throw new Error("unsupported_browser");
    const target: Target = { tabId, documentIds: [documentId] };
    const isCurrent = async (): Promise<boolean> => {
      const active = await activeTab();
      if (
        active?.id !== tabId ||
        secureAddress(active.url)?.origin !== origin
      )
        return false;
      try {
        const check = await inject(target, "check", nonce, origin);
        return (
          check?.frameId === 0 &&
          check.documentId === documentId &&
          check.result === "ready"
        );
      } catch {
        return false;
      }
    };

    await ctx.host.request("authenticate", {
      role: "browser",
      bearer: credential,
      build: buildIdentifier(browser.runtime.getManifest().version),
    });
    ctx.phase = "desktop_approval";
    ctx.approvalSince = Date.now();
    const { ticket } = await ctx.host.request("prepare_fill", {
      tab_id: tabId,
      document_id: documentId,
      origin,
      action: prepared.action,
      nonce,
      fields: "both",
    });
    if (
      typeof ticket !== "string" ||
      ticket.length === 0 ||
      ticket.length > 256
    )
      throw new Error("invalid_response");
    if (!(await isCurrent())) throw new Error("document_changed");
    if (operation !== ctx) return;
    ctx.phase = "finishing";
    redeemSent = true;
    const login = await ctx.host.request("redeem_fill", { ticket });
    let outcome: FillOutcome = "cancelled_before_write";
    if (
      typeof login.username !== "string" ||
      typeof login.password !== "string"
    ) {
      throw new Error("invalid_response");
    }
    if (operation === ctx && (await isCurrent()) && operation === ctx) {
      try {
        const reply = await inject(target, "fill", nonce, origin, {
          username: login.username,
          password: login.password,
        });
        outcome =
          reply?.result === "filled" ||
          reply?.result === "cancelled_before_write"
            ? reply.result
            : "unknown";
      } catch {
        outcome = "unknown";
      }
    }
    await ctx.host.request("fill_ack", {
      ticket,
      receipt: "received",
      outcome,
    });
    end(ctx, outcome);
  } catch (error) {
    const code = reason(error);
    end(
      ctx,
      redeemSent &&
        ["native_unavailable", "invalid_response", "expired"].includes(code)
        ? "delivery_unknown"
        : code,
    );
  }
}

async function handle(op: PopupOp, phase: unknown): Promise<PopupState> {
  switch (op) {
    case "open":
      // The browser closes the popup while the person answers on the desktop, so a popup
      // that opens next shows the outcome. Once shown, the outcome is over: without this a
      // paired or filled popup would offer no fill until the browser stops the background.
      if (!operation && shown) last = "idle";
      break;
    case "seen":
      // A late message about an earlier outcome says nothing about this one.
      if (!operation && phase === last) shown = true;
      break;
    case "pair":
      void pair().catch(() => {});
      break;
    case "confirm":
      void confirm().catch(() => {});
      break;
    case "fill":
      void fill().catch(() => {});
      break;
    case "cancel":
      if (operation && !["finishing", "pair_waiting"].includes(operation.phase))
        end(operation, "cancelled");
      break;
    case "forget":
      if (!operation) {
        await (await credentialStore()).remove("pairBearer");
        last = "forgotten";
        shown = false;
      }
      break;
    case "state":
      break;
  }
  return state();
}

/** End a fill that waits for the desktop when the tab it read can no longer be the target. */
function leaveApproval(changed: (ctx: Operation) => boolean): void {
  const ctx = operation;
  if (ctx?.phase === "desktop_approval" && changed(ctx))
    end(ctx, "document_changed");
}

export default defineBackground(() => {
  // Neither needs a permission beyond the manifest's: a navigation shows as a loading
  // status and removal carries no tab details. Switching to another tab ends nothing: the
  // write is still refused unless the document that was read is the one in the tab. Closing
  // the popup is not a tab event, so it ends nothing either.
  browser.tabs.onUpdated.addListener((tabId, change) =>
    leaveApproval(
      (ctx) =>
        ctx.tabId === tabId &&
        (change.status === "loading" || change.url !== undefined),
    ),
  );
  browser.tabs.onRemoved.addListener((tabId) =>
    leaveApproval((ctx) => ctx.tabId === tabId),
  );
  browser.runtime.onMessage.addListener(
    (
      message: unknown,
      sender: { id?: string; url?: string },
      respond: (state: PopupState) => void,
    ) => {
      const { op, phase } = (message ?? {}) as { op?: unknown; phase?: unknown };
      // Compare against this installation's own popup address. One browser assigns a random
      // internal address per profile, so no fixed origin would be correct.
      if (
        sender.id !== browser.runtime.id ||
        sender.url !== browser.runtime.getURL("/popup.html") ||
        !isPopupOp(op)
      )
        return false;
      handle(op, phase).then(respond, () =>
        respond({ paired: false, phase: "storage_unavailable" }),
      );
      return true;
    },
  );
});
