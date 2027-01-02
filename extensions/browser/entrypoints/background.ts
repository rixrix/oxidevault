// OxideVault · rixrix/oxidevault · OVLT-4F564C54
// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-OVR] [DES-GESTURE] [DES-FORM] [DES-DELIVERY]
import { browser } from "wxt/browser";
import { defineBackground } from "wxt/utils/define-background";
import {
  visitLoginForm,
  type FormLogin,
  type FormReply,
  type FormStep,
} from "../lib/form";
import { openHost, type Host } from "../lib/native";
import { isMapped } from "../lib/state";
import { CLIENT_LABEL, credentialStore } from "../lib/platform";
import {
  POPUP_OPS,
  buildIdentifier,
  type FillOutcome,
  type PopupOp,
  type PopupState,
} from "../lib/protocol";

interface Operation {
  gesture?: boolean;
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
  error instanceof Error && isMapped(error.message) ? error.message : "unknown";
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

const subscribers = new Set<(report: PopupState) => void>();
// @see docs/specs/430-browser-fill/spec.md [FR-2] [FR-5] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-GESTURE]
function publish(): void {
  if (!subscribers.size) return;
  void state().catch(() => ({ paired: false, phase: "storage_unavailable" }))
    .then(report => subscribers.forEach(send => send(report)));
}

// Only fixed outcome words survive a background restart. Never store native error text.
function badge(text: string): void {
  void browser.action.setBadgeText({ text }).catch(() => {});
}
function outcome(status: string): void {
  last = isMapped(status) ? status : "unknown";
  shown = false;
  badge(last === "filled" ? "OK" : "!");
  void browser.storage.session.set({ fillOutcome: last }).catch(() => {});
}
async function restore(): Promise<void> {
  const { fillOutcome } = await browser.storage.session.get("fillOutcome");
  if (!operation && last === "idle" && typeof fillOutcome === "string" && isMapped(fillOutcome))
    last = fillOutcome;
}

function begin(phase: string, gesture = false): Operation {
  if (operation) throw new Error("busy");
  let host: Host;
  try {
    host = openHost();
  } catch {
    last = "native_unavailable";
    shown = false;
    if (gesture) outcome(last);
    publish();
    throw new Error(last);
  }
  const ctx: Operation = { phase, host, gesture };
  operation = ctx;
  last = "idle";
  shown = false;
  // A new gesture supersedes an earlier unread result even if the worker stops.
  if (gesture) void browser.storage.session.remove("fillOutcome").catch(() => {});
  if (gesture) badge("…");
  publish();
  return ctx;
}

function end(ctx: Operation, status: string): void {
  if (operation !== ctx) return;
  clearTimeout(ctx.timer);
  operation = undefined;
  last = status;
  shown = false;
  ctx.host.close();
  if (ctx.gesture) outcome(status);
  publish();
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

// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
async function pair(): Promise<void> {
  const ctx = begin("pair_waiting");
  try {
    if (await bearer()) throw new Error("already_paired");
    const { code } = await ctx.host.request("pair_begin", { role: "browser", label: CLIENT_LABEL });
    if (typeof code !== "string" || !/^\d{6}$/.test(code))
      throw new Error("invalid_response");
    ctx.code = code;
    ctx.phase = "compare";
    publish();
    ctx.timer = setTimeout(() => end(ctx, "expired"), 120_000);
  } catch (error) {
    end(ctx, reason(error));
  }
}

// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
async function confirm(): Promise<void> {
  const ctx = operation;
  if (ctx?.phase !== "compare" || ctx.code === undefined) return;
  ctx.phase = "pair_waiting";
  publish();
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

// @see docs/specs/430-browser-fill/spec.md [FR-3] [FR-4] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-FORM]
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

type GestureTab = { id?: number; windowId?: number; url?: string };
// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
async function fill(tab: GestureTab, gesture = false): Promise<void> {
  const ctx = begin("checking", gesture);
  let redeemSent = false;
  try {
    const credential = await bearer();
    if (!credential) throw new Error("unpaired");
    const tabId = tab?.id;
    const address = secureAddress(tab?.url);
    if (typeof tabId !== "number" || !address) throw new Error("not_https");
    const origin = address.origin;
    // The tab query only vetoes a stale target. It can never select a replacement.
    const active = await activeTab();
    if (active?.id !== tabId || secureAddress(active.url)?.origin !== origin)
      throw new Error("document_changed");
    if (operation !== ctx) return;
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
      !prepared || typeof prepared !== "object" ||
      !prepared.action || !["both", "username", "password"].includes(prepared.fields)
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
    publish();
    const { ticket } = await ctx.host.request("prepare_fill", {
      tab_id: tabId,
      document_id: documentId,
      origin,
      action: prepared.action,
      nonce,
      fields: prepared.fields,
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
    publish();
    redeemSent = true;
    const login = await ctx.host.request("redeem_fill", { ticket });
    let outcome: FillOutcome = "cancelled_before_write";
    if (
      (prepared.fields === "password" ? "username" in login : typeof login.username !== "string") ||
      (prepared.fields === "username" ? "password" in login : typeof login.password !== "string")
    ) {
      throw new Error("invalid_response");
    }
    if (operation === ctx && (await isCurrent()) && operation === ctx) {
      try {
        const reply = await inject(target, "fill", nonce, origin, {
          ...(typeof login.username === "string" ? { username: login.username } : {}),
          ...(typeof login.password === "string" ? { password: login.password } : {}),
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

// @see docs/specs/430-browser-fill/spec.md [FR-2] [FR-5] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-GESTURE]
async function handle(op: PopupOp, phase: unknown, tab?: GestureTab): Promise<PopupState> {
  switch (op) {
    case "open":
      // The browser closes the popup while the person answers on the desktop, so a popup
      // that opens next shows the outcome. Once shown, the outcome is over: without this a
      // paired or filled popup would offer no fill until the browser stops the background.
      if (!operation && shown) {
        last = "idle";
        shown = false;
        badge("");
      } else if (!operation && last === "idle") await restore();
      break;
    case "seen":
      // A late message about an earlier outcome says nothing about this one.
      if (!operation && phase === last && last !== "idle") {
        shown = true;
        badge("");
        await browser.storage.session.remove("fillOutcome");
      }
      break;
    case "pair":
      void pair().catch(() => {});
      break;
    case "confirm":
      void confirm().catch(() => {});
      break;
    case "fill":
      void fill(tab ?? {}).catch(() => {});
      break;
    case "cancel":
      if (operation && !["finishing", "pair_waiting"].includes(operation.phase))
        end(operation, "cancelled");
      break;
    case "forget":
      if (!operation) {
        await (await credentialStore()).remove("pairBearer");
        last = "forgotten";
        publish();
        shown = false;
      }
      break;
    case "state":
      break;
  }
  return state();
}

// @see docs/specs/430-browser-fill/spec.md [FR-2] [FR-5] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-GESTURE]
/** End a fill that waits for the desktop when the tab it read can no longer be the target. */
function leaveApproval(changed: (ctx: Operation) => boolean): void {
  const ctx = operation;
  if (ctx?.phase === "desktop_approval" && changed(ctx))
    end(ctx, "document_changed");
}

export default defineBackground(() => {
  browser.runtime.onInstalled.addListener(({ reason }) => {
    browser.contextMenus.create({
      id: "fill", title: "Fill this login with OxideVault", contexts: ["page", "editable"],
    });
    if (reason === "install")
      void browser.tabs.create({ url: browser.runtime.getURL("/welcome.html") });
  });
  // Missing gesture metadata must never fall back to a later active tab query.
  browser.commands.onCommand.addListener((name, tab) => {
    if (name === "fill" && tab?.id !== undefined) void fill(tab, true).catch(() => {});
  });
  browser.contextMenus.onClicked.addListener((info, tab) => {
    if (info.menuItemId === "fill" && !info.frameId && tab?.id !== undefined)
      void fill(tab, true).catch(() => {});
  });
  browser.runtime.onConnect.addListener(port => {
    if (port.name !== "popup" || port.sender?.id !== browser.runtime.id ||
        port.sender?.url !== browser.runtime.getURL("/popup.html")) {
      port.disconnect();
      return;
    }
    const send = (report: PopupState) => {
      if (!subscribers.has(send)) return;
      try { port.postMessage(report); } catch { subscribers.delete(send); }
    };
    subscribers.add(send);
    port.onDisconnect.addListener(() => subscribers.delete(send));
    void handle("open", undefined).then(send, () => send({ paired: false, phase: "storage_unavailable" }));
  });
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
      const { op, phase, tab } = (message ?? {}) as { op?: unknown; phase?: unknown; tab?: GestureTab };
      // Compare against this installation's own popup address. One browser assigns a random
      // internal address per profile, so no fixed origin would be correct.
      if (
        sender.id !== browser.runtime.id ||
        sender.url !== browser.runtime.getURL("/popup.html") ||
        !isPopupOp(op)
      )
        return false;
      handle(op, phase, tab).then(respond, () =>
        respond({ paired: false, phase: "storage_unavailable" }),
      );
      return true;
    },
  );
});
