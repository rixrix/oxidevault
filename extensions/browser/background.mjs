import { visitLoginForm } from "./form.mjs";
import { openHost } from "./native.mjs";

const trustedStorage = () =>
  chrome.storage.local.setAccessLevel({ accessLevel: "TRUSTED_CONTEXTS" });
const validBearer = (value) =>
  typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
const activeTab = async () =>
  (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0];
const messages = new Set([
  "state",
  "pair",
  "confirm",
  "fill",
  "forget",
  "cancel",
]);
let operation;
let last = "idle";

async function bearer() {
  await trustedStorage();
  const { pairBearer } = await chrome.storage.local.get("pairBearer");
  return validBearer(pairBearer) ? pairBearer : null;
}

function begin(phase) {
  if (operation) throw new Error("busy");
  let host;
  try {
    host = openHost();
  } catch {
    last = "native_unavailable";
    throw new Error(last);
  }
  const ctx = { phase, host };
  operation = ctx;
  last = "idle";
  return ctx;
}

function end(ctx, status) {
  if (operation !== ctx) return;
  clearTimeout(ctx.timer);
  operation = undefined;
  last = status;
  ctx.host.close();
}

async function state() {
  return {
    paired: Boolean(await bearer()),
    phase: operation?.phase || last,
    code: operation?.code,
  };
}

async function pair() {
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
    end(ctx, error.message);
  }
}

async function confirm() {
  const ctx = operation;
  if (ctx?.phase !== "compare") return;
  ctx.phase = "pair_waiting";
  try {
    const auth = await ctx.host.request("pair_confirm", { code: ctx.code });
    if (operation !== ctx) return;
    if (!validBearer(auth.bearer)) throw new Error("invalid_response");
    await trustedStorage();
    if (operation !== ctx) return;
    await chrome.storage.local.set({ pairBearer: auth.bearer });
    end(ctx, "paired");
  } catch (error) {
    end(ctx, error.message);
  }
}

function inject(target, step, nonce, origin, login = null) {
  return chrome.scripting.executeScript({
    target,
    world: "ISOLATED",
    func: visitLoginForm,
    args: [step, nonce, origin, login],
  });
}

async function fill() {
  const ctx = begin("checking");
  let redeemSent = false;
  try {
    const credential = await bearer();
    if (!credential) throw new Error("unpaired");
    const tab = await activeTab();
    if (!tab?.id || !tab.url?.startsWith("https://"))
      throw new Error("not_https");
    const origin = new URL(tab.url).origin;
    const nonce = crypto.randomUUID();
    const [probe] = await inject(
      { tabId: tab.id, frameIds: [0] },
      "prepare",
      nonce,
      origin,
    );
    if (probe?.frameId !== 0 || !probe.documentId || !probe.result?.action)
      throw new Error("no_form");
    const target = { tabId: tab.id, documentIds: [probe.documentId] };
    async function isCurrent() {
      const active = await activeTab();
      if (
        active?.id !== tab.id ||
        !active.url ||
        new URL(active.url).origin !== origin
      )
        return false;
      try {
        const [check] = await inject(target, "check", nonce, origin);
        return check?.frameId === 0 && check.result === "ready";
      } catch {
        return false;
      }
    }

    await ctx.host.request("authenticate", {
      role: "browser",
      bearer: credential,
    });
    ctx.phase = "desktop_approval";
    const { ticket } = await ctx.host.request("prepare_fill", {
      tab_id: tab.id,
      document_id: probe.documentId,
      origin,
      action: probe.result.action,
      nonce,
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
    let outcome = "cancelled_before_write";
    if (
      typeof login.username !== "string" ||
      typeof login.password !== "string"
    ) {
      throw new Error("invalid_response");
    }
    if (operation === ctx && (await isCurrent()) && operation === ctx) {
      try {
        const [reply] = await inject(target, "fill", nonce, origin, {
          username: login.username,
          password: login.password,
        });
        outcome = ["filled", "cancelled_before_write"].includes(reply?.result)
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
    end(
      ctx,
      redeemSent &&
        ["native_unavailable", "invalid_response", "expired"].includes(
          error.message,
        )
        ? "delivery_unknown"
        : error.message,
    );
  }
}

chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (
    sender.id !== chrome.runtime.id ||
    sender.url !== chrome.runtime.getURL("popup.html") ||
    !messages.has(message?.op)
  )
    return false;
  (async () => {
    switch (message.op) {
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
        if (
          operation &&
          !["finishing", "pair_waiting"].includes(operation.phase)
        )
          end(operation, "cancelled");
        break;
      case "forget":
        if (!operation) {
          await trustedStorage();
          await chrome.storage.local.remove("pairBearer");
          last = "forgotten";
        }
        break;
    }
    respond(await state());
  })().catch(() => respond({ paired: false, phase: "storage_unavailable" }));
  return true;
});
