import { browser } from "wxt/browser";
import type { Action } from "../../lib/messages.ts";
import { CREDENTIAL_AREA } from "../../lib/platform";
import { type PopupOp, type PopupState } from "../../lib/protocol";
import { describe, type PageInfo, type View } from "../../lib/state.ts";

// All text goes in with textContent. Nothing here builds markup from a string.

const element = (id: string): HTMLElement => {
  const found = document.getElementById(id);
  if (!found) throw new Error("missing element");
  return found;
};

function node<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const made = document.createElement(tag);
  if (className) made.className = className;
  if (text !== undefined) made.textContent = text;
  return made;
}

async function pageInfo(): Promise<PageInfo | null> {
  try {
    const [tab] = await browser.tabs.query({
      active: true,
      lastFocusedWindow: true,
    });
    if (!tab?.url || !URL.canParse(tab.url)) return null;
    const address = new URL(tab.url);
    return { secure: address.protocol === "https:", host: address.host };
  } catch {
    return null;
  }
}

let report: PopupState | null = null;
let page: PageInfo | null = null;
let view: View | null = null;
let signature = "";
let busy = false;
let told = "";

function button(action: Action): HTMLButtonElement {
  const made = node("button", undefined, action.label);
  made.type = "button";
  made.dataset["variant"] = action.variant;
  made.dataset["op"] = action.op;
  made.addEventListener("click", () => void act(action));
  return made;
}

function build(next: View): void {
  const badge = element("badge");
  badge.textContent = next.badge;
  badge.dataset["tone"] = next.tone;
  const content = element("content");
  const footer = element("footer");
  content.replaceChildren();
  footer.replaceChildren();
  // A blocking condition is an alert; anything else is a plain line.
  const body = node("div");
  body.setAttribute("role", next.alert ? "alert" : "status");
  body.append(
    node("h1", undefined, next.heading),
    node("p", next.alert ? "alert" : "explanation", next.explanation),
  );
  content.append(body);
  if (next.code !== null) {
    const code = node("output", "code", next.code);
    code.setAttribute("aria-label", "Pairing code");
    content.append(code);
  }
  if (next.rows.length > 0) {
    const list = node("dl", "rows");
    for (const [label, value] of next.rows)
      list.append(node("dt", undefined, label), node("dd", undefined, value));
    content.append(list);
  }
  if (next.countdown) {
    const row = node("div", "progress-row");
    const meter = node("progress");
    meter.max = next.countdown.total;
    meter.setAttribute("aria-label", "Approval time left");
    const label = node("span", "countdown");
    label.id = "countdown";
    row.append(meter, label);
    content.append(row);
  }
  const buttons = node("div", "buttons");
  if (next.secondary) buttons.append(button(next.secondary));
  const primary = button(next.primary);
  primary.id = "primary";
  buttons.prepend(primary);
  footer.append(buttons, node("p", "hint", "Next: " + next.hint));
}

function tick(next: View): void {
  const countdown = next.countdown;
  if (!countdown) return;
  const meter = document.querySelector("progress");
  if (meter) {
    meter.value = countdown.remaining;
    meter.setAttribute("aria-valuetext", countdown.label);
  }
  element("countdown").textContent = countdown.label;
}

function draw(): void {
  const next = describe({
    report,
    page,
    now: Date.now(),
    session: CREDENTIAL_AREA === "session",
  });
  // Rebuild only when the state changes, so a poll never steals the keyboard focus.
  const changed = JSON.stringify({ ...next, countdown: null });
  if (changed !== signature) {
    signature = changed;
    build(next);
    element("primary").focus();
  }
  view = next;
  tick(next);
  // Say what was drawn, once, so that the next popup can start afresh.
  if (report && report.phase !== told) {
    told = report.phase;
    void browser.runtime
      .sendMessage({ op: "seen" satisfies PopupOp, phase: told })
      .catch(() => {});
  }
}

async function send(op: PopupOp): Promise<void> {
  try {
    const answer: PopupState = await browser.runtime.sendMessage({ op });
    report = answer;
  } catch {
    report = null;
  }
  draw();
}

async function act(action: Action): Promise<void> {
  if (action.op === "close") {
    window.close();
    return;
  }
  if (busy) return;
  busy = true;
  try {
    await send(action.op);
  } finally {
    busy = false;
  }
}

// Closing the popup does not cancel. The browser closes it whenever it loses focus, and the
// person must switch to the desktop to approve. The background owns the request.

page = await pageInfo();
await send("open");
setInterval(() => void send("state"), 400);
