// @see docs/specs/430-browser-fill/spec.md [FR-2] [FR-3] [FR-4] [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-GESTURE] [DES-FORM] [DES-DELIVERY]
// Unit tests for the built extension. Each test runs once per target against the files a
// browser would load. Set OXIDEVAULT_EXTENSION_TARGETS to "chromium" or "firefox" to run one.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import {
  CHROMIUM_ID,
  GECKO_ID,
  loadBackground,
  outputDirectory,
  pageFunctionSource,
  readManifest,
} from "./built.mjs";
import { firefoxCommands } from "./firefox-fixture.mjs";
import * as leak from "./leak.mjs";

const targets = (
  process.env.OXIDEVAULT_EXTENSION_TARGETS || "chromium,firefox"
).split(",");
const BEARER = "a".repeat(64);
const DESKTOP_BUILD = "0.2.6+synthetic.1";
const ORIGIN = "https://login.example.test";

// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
test("the Chromium manifest keeps its identifier and a service worker", {
  skip: !targets.includes("chromium"),
}, () => {
  const manifest = readManifest("chromium");
  const id = createHash("sha256")
    .update(Buffer.from(manifest.key, "base64"))
    .digest("hex")
    .slice(0, 32)
    .replace(/[0-9a-f]/g, (n) => String.fromCharCode(97 + parseInt(n, 16)));
  assert.equal(id, CHROMIUM_ID);
  assert.deepEqual(manifest.background, { service_worker: "background.js" });
  assert.equal(manifest.minimum_chrome_version, "106");
  assert.equal(manifest.browser_specific_settings, undefined);
});

// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
test("the Firefox manifest is an event page with a fixed identifier and no key", {
  skip: !targets.includes("firefox"),
}, () => {
  const manifest = readManifest("firefox");
  assert.equal(manifest.key, undefined);
  assert.equal(manifest.minimum_chrome_version, undefined);
  assert.deepEqual(manifest.background, { scripts: ["background.js"] });
  assert.deepEqual(manifest.browser_specific_settings, {
    gecko: {
      id: GECKO_ID,
      strict_min_version: "153.0",
      data_collection_permissions: { required: ["none"] },
    },
  });
});

function fakeDocument({ shadowed = false } = {}) {
  class HTMLInputElement {
    constructor(type, autocomplete) {
      this.type = type;
      this.autocomplete = autocomplete;
      this.value = "";
      this.isConnected = true;
      this.events = [];
    }
    getClientRects() {
      return [{}];
    }
    matches() {
      return false;
    }
    closest() {
      return null;
    }
    hasAttribute() {
      return false;
    }
    dispatchEvent(event) {
      this.events.push(event.type);
    }
  }
  const state = new WeakMap();
  // Controls that carry a formaction: inside the form, or anywhere in the document with
  // a form attribute that names this form. Each is { formaction, form }.
  const claimed = [];
  class Element {
    attrs = {};
    getAttribute(name) {
      return this.attrs[name] ?? null;
    }
    querySelectorAll() {
      return this.inside ?? [];
    }
  }
  const control = (attrs) => Object.assign(new Element(), { attrs });
  class Node {
    get baseURI() {
      return ORIGIN + "/";
    }
  }
  class HTMLFormElement extends Element {
    get action() {
      return state.get(this).action;
    }
    get elements() {
      return state.get(this).controls;
    }
  }
  const username = new HTMLInputElement("text", "username");
  const password = new HTMLInputElement("password", "current-password");
  const form = new HTMLFormElement();
  const inner = { action: ORIGIN + "/session", controls: [username, password] };
  state.set(form, inner);
  if (shadowed) {
    // A control named "action" or "elements" becomes an own property of the form.
    for (const name of ["action", "elements"]) {
      const hidden = new HTMLInputElement("hidden", "");
      hidden.getClientRects = () => [];
      hidden.value = "https://different.invalid/";
      inner.controls.push(hidden);
      Object.defineProperty(form, name, { value: hidden });
    }
  }
  const timers = [];
  const forms = [form];
  // The list of forms is a getter on the prototype, as in a browser, so a page element
  // named "forms" can shadow it on the document itself.
  class Document extends Node {
    get forms() {
      return forms;
    }
    querySelectorAll(selector) {
      if (selector === "input") return forms.length ? [] : inner.controls;
      return claimed;
    }
  }
  const document = new Document();
  document.visibilityState = "visible";
  // A second form with one username and one password field, and the given action.
  const addForm = (action) => {
    const extra = new HTMLFormElement();
    state.set(extra, {
      action,
      controls: [
        new HTMLInputElement("text", "username"),
        new HTMLInputElement("password", "current-password"),
      ],
    });
    forms.push(extra);
    return extra;
  };
  const globals = {
    HTMLInputElement,
    HTMLFormElement,
    Document,
    Element,
    Node,
    location: { protocol: "https:", origin: ORIGIN },
    document,
    getComputedStyle: () => ({ visibility: "visible" }),
    Event: class {
      constructor(type) {
        this.type = type;
      }
    },
    URL,
    setTimeout: (fn) => timers.push(fn),
  };
  const context = vm.createContext(globals);
  context.window = context;
  context.top = context;
  return { context, inner, form, username, password, HTMLInputElement, forms, addForm, claimed, control };
}

for (const target of targets) {
  const manifest = readManifest(target);

  test(target + ": popup subscribes only from the packaged page and receives changes", async () => {
    const bg = loadBackground(target);
    const reports = [];
    const port = {
      name: "popup", sender: { id: bg.id, url: "https://example.test/popup.html" },
      postMessage: (report) => reports.push(report.phase),
      onDisconnect: { addListener(fn) { this.close = fn; } },
      disconnect() { this.closed = true; },
    };
    bg.connect(port);
    assert.equal(port.closed, true);
    bg.connect({ ...port, sender: { id: bg.id, url: bg.popupUrl } });
    await bg.settle();
    assert.deepEqual(reports, ["idle"]);
    await bg.send("pair");
    await bg.answer({ ok: true, result: { code: "123456" } });
    assert.ok(reports.includes("pair_waiting"));
    assert.equal(reports.at(-1), "compare");
    port.onDisconnect.close();
    await bg.send("cancel");
    await bg.settle();
    assert.equal(reports.at(-1), "compare");
  });

  test(target + ": only install opens the packaged guide", async () => {
    const bg = loadBackground(target);
    bg.install({ reason: "update" });
    assert.equal(bg.opened, undefined);
    assert.deepEqual(bg.menu.contexts.slice().sort().join(","), "editable,page");
    bg.install({ reason: "install" });
    assert.equal(bg.opened, bg.popupUrl.replace("popup.html", "welcome.html"));
    assert.equal(manifest.options_ui.page, "options.html");
    assert.deepEqual(Object.keys(manifest.commands).sort(), ["_execute_action", "fill"]);
    for (const name of ["welcome", "options"]) {
      const html = fs.readFileSync(path.join(outputDirectory(target), name + ".html"), "utf8");
      assert.doesNotMatch(html, /https?:|<style|<script(?![^>]*\bsrc=)/);
    }
  });

  // @see docs/specs/430-browser-fill/spec.md [FR-2] [FR-5] [NFR-1]
  // @see docs/specs/430-browser-fill/design.md [DES-GESTURE]
  test(target + ": popup clicks cannot retarget an open popup", async () => {
    const bg = loadBackground(target);
    bg[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
    const sender = { id: bg.id, url: bg.popupUrl };
    for (const tab of [undefined, { id: 30, url: ORIGIN }, { id: 7, url: "https://other.example.test" }]) {
      await bg.deliver({ op: "fill", tab }, sender);
      await bg.settle();
      assert.equal(bg.injections.length, 0);
    }
  });

  for (const gesture of ["command", "menu"]) {
    // @see docs/specs/430-browser-fill/spec.md [FR-2] [FR-5] [NFR-1]
    // @see docs/specs/430-browser-fill/design.md [DES-GESTURE]
    test(target + ": " + gesture + " uses the same approval path", async () => {
      const bg = loadBackground(target);
      bg[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
      bg.inject = () => [{ frameId: 0, documentId: "doc", result: { fields: "username", action: ORIGIN } }];
      if (gesture === "command") bg.command("fill", bg.tab);
      else bg.click({ menuItemId: "fill" }, bg.tab);
      await bg.answer({ ok: true, result: { build: DESKTOP_BUILD } });
      assert.equal((await bg.send("state")).phase, "desktop_approval");
      const ask = await bg.answer({ ok: false, code: "denied" });
      assert.equal(ask.fields, "username");
      assert.equal(ask.tab_id, bg.tab.id);
      assert.equal(bg.session.fillOutcome, "denied");
      assert.equal(bg.badge, "!");
      assert.equal(bg.injections.length, 1);
    });
    test(target + ": " + gesture + " cannot follow a tab switch", async () => {
      const bg = loadBackground(target);
      bg[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
      bg.install({ reason: "update" });
      const original = bg.tab;
      bg.tab = { ...original, id: 99 };
      if (gesture === "command") bg.command("fill", original);
      else bg.click({ menuItemId: bg.menu.id }, original);
      await bg.settle();
      assert.ok(bg.injections.every(call => call.target.tabId === original.id));
      assert.ok(["no_form", "document_changed"].includes(bg.session.fillOutcome));
      assert.equal(bg.badge, "!");
      const restarted = loadBackground(target);
      restarted.session.fillOutcome = bg.session.fillOutcome;
      assert.equal((await restarted.send("open")).phase, bg.session.fillOutcome);
      await restarted.deliver({ op: "seen", phase: bg.session.fillOutcome },
        { id: restarted.id, url: restarted.popupUrl });
      assert.equal((await restarted.send("open")).phase, "idle");
    });
  }

  test(target + ": ordinary pages cannot call or monitor the extension", () => {
    assert.equal(manifest.manifest_version, 3);
    assert.deepEqual(manifest.permissions.toSorted(), [
      "activeTab",
      "contextMenus",
      "nativeMessaging",
      "scripting",
      "storage",
    ]);
    for (const property of [
      "host_permissions",
      "optional_permissions",
      "optional_host_permissions",
      "content_scripts",
      "externally_connectable",
      "web_accessible_resources",
    ]) {
      assert.equal(manifest[property], undefined);
    }
    // The icon sizes are asserted by the icon test below.
    const { default_icon: icons, ...action } = manifest.action;
    assert.deepEqual(action, {
      default_title: "OxideVault",
      default_popup: "popup.html",
    });
    assert.deepEqual(icons, manifest.icons);
  });

  test(target + ": extension pages may load packaged code only", () => {
    const policy = manifest.content_security_policy.extension_pages;
    const directives = Object.fromEntries(
      policy.split(";").map((part) => {
        const [name, ...values] = part.trim().split(/\s+/);
        return [name, values];
      }),
    );
    assert.deepEqual(directives["default-src"], ["'none'"]);
    assert.deepEqual(directives["script-src"], ["'self'"]);
    assert.deepEqual(directives["object-src"], ["'none'"]);
    assert.deepEqual(directives["img-src"], ["'self'"]);
    assert.doesNotMatch(policy, /unsafe|https?:|wss?:|\*|blob:|data:/);
    const directory = outputDirectory(target);
    const popup = fs.readFileSync(path.join(directory, "popup.html"), "utf8");
    for (const [, reference] of popup.matchAll(/(?:src|href)="([^"]*)"/g)) {
      assert.match(reference, /^\/(chunks|assets|icons)\//);
      assert.ok(fs.existsSync(path.join(directory, reference)));
    }
    assert.doesNotMatch(popup, /<script(?![^>]*\bsrc=)/);
  });

  // @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
  // @see docs/specs/430-browser-fill/design.md [DES-OVR]
  test(target + ": pairing stores the credential in the protected area only", async () => {
    const background = loadBackground(target);
    assert.equal((await background.send("state")).paired, false);
    await background.send("pair");
    const begin = await background.answer({
      ok: true,
      result: { code: "123456" },
    });
    assert.equal(background.port().name, "dev.oxidevault.browser");
    assert.deepEqual(
      { ...begin, id: null },
      { v: 4, id: null, op: "pair_begin", role: "browser", label: target },
    );
    assert.deepEqual(
      { ...(await background.send("state")) },
      { paired: false, phase: "compare", code: "123456" },
    );
    await background.send("confirm");
    const confirm = await background.answer({
      ok: true,
      result: { bearer: BEARER },
    });
    assert.equal(confirm.op, "pair_confirm");
    assert.equal(confirm.code, "123456");
    assert.deepEqual(
      { ...(await background.send("state")) },
      { paired: true, phase: "paired", code: undefined },
    );
    if (target === "firefox") {
      // This browser cannot restrict local storage, so the credential stays in memory.
      assert.deepEqual(Object.keys(background.session), ["pairBearer"]);
      assert.deepEqual(Object.keys(background.local), []);
      assert.ok(background.storageLog.every(([area]) => area === "session"));
    } else {
      assert.deepEqual(Object.keys(background.local), ["pairBearer"]);
      assert.deepEqual(Object.keys(background.session), []);
      const write = background.storageLog.findIndex(([, op]) => op === "set");
      assert.deepEqual(background.storageLog[write - 1], [
        "local",
        "setAccessLevel",
        "TRUSTED_CONTEXTS",
      ]);
    }
    assert.equal(background.port().disconnected, true);
    await background.send("forget");
    assert.equal((await background.send("state")).paired, false);
    assert.deepEqual(Object.keys(background.local), []);
    assert.deepEqual(Object.keys(background.session), []);
  });

  test(target + ": a drawn outcome makes way for a fill and an undrawn one does not", async () => {
    const background = loadBackground(target);
    const phase = async (op) => (await background.send(op)).phase;
    const drawn = (name) =>
      background.deliver(
        { op: "seen", phase: name },
        { id: background.id, url: background.popupUrl },
      );
    await background.send("pair");
    await background.answer({ ok: true, result: { code: "123456" } });
    // Saying that something was drawn never ends or hides a request that is running.
    await drawn("compare");
    assert.equal(await phase("open"), "compare");
    await background.send("confirm");
    await background.answer({ ok: true, result: { bearer: BEARER } });
    // Answers alone do not count. The browser can close a popup before it draws.
    assert.equal(await phase("state"), "paired");
    assert.equal(await phase("open"), "paired");
    assert.equal(await phase("open"), "paired");
    // Nor does a late message about another outcome.
    await drawn("denied");
    assert.equal(await phase("open"), "paired");
    await drawn("paired");
    assert.equal(await phase("state"), "paired");
    assert.equal(await phase("open"), "idle");
    assert.equal((await background.send("state")).paired, true);
    // The next outcome starts undrawn, although the one before it was drawn.
    assert.equal(await phase("pair"), "already_paired");
    assert.equal(await phase("open"), "already_paired");
    await drawn("already_paired");
    assert.equal(await phase("open"), "idle");
    // A page or another extension cannot say it.
    assert.equal(await phase("pair"), "already_paired");
    await background.deliver(
      { op: "seen", phase: "already_paired" },
      { id: background.id, url: "https://login.example.test/popup.html" },
    );
    assert.equal(await phase("open"), "already_paired");
  });

  test(target + ": only the matching v2 response completes its outstanding operation", async () => {
    for (const [reply, phase] of [
      [(id) => ({ v: 4, id: id + "-stale", ok: true, result: { code: "123456" } }), "invalid_response"],
      [(id) => ({ v: 1, id, ok: true, result: { code: "123456" } }), "invalid_response"],
      [(id) => ({ v: 3, id, ok: true, result: { code: "123456" } }), "invalid_response"],
      [(id) => ({ v: 4, id, ok: true, result: ["123456"] }), "invalid_response"],
      [(id) => ({ v: 4, id, ok: true, result: { code: "12345x" } }), "invalid_response"],
      [(id) => ({ v: 4, id, ok: false, code: "synthetic backend details" }), "native_error"],
      [(id) => ({ v: 4, id, ok: false, code: "unsupported_version" }), "unsupported_version"],
      [(id) => ({ v: 4, id, ok: false, code: "locked" }), "locked"],
    ]) {
      const background = loadBackground(target);
      await background.send("pair");
      await background.settle();
      const port = background.port();
      port.message(reply(port.sent[0].id));
      await background.settle();
      assert.equal((await background.send("state")).phase, phase);
      assert.equal(port.disconnected, true);
      assert.equal(port.sent.length, 1);
    }
    const background = loadBackground(target);
    await background.send("pair");
    assert.equal((await background.send("fill")).phase, "pair_waiting");
    await background.settle();
    background.port().drop();
    await background.settle();
    assert.equal((await background.send("state")).phase, "native_unavailable");
    background.connectFails = true;
    assert.equal((await background.send("pair")).phase, "native_unavailable");
  });

  // @see docs/specs/430-browser-fill/spec.md [FR-2] [FR-5] [NFR-1]
  // @see docs/specs/430-browser-fill/design.md [DES-GESTURE]
  test(target + ": only this installation's popup can command the background", async () => {
    const background = loadBackground(target);
    const popup = { id: background.id, url: background.popupUrl };
    for (const [message, sender] of [
      [{ op: "pair" }, { ...popup, id: "another-extension" }],
      [{ op: "pair" }, { ...popup, url: "https://login.example.test/popup.html" }],
      [{ op: "pair" }, { id: background.id }],
      [{ op: "export" }, popup],
      [null, popup],
    ]) {
      assert.equal(await background.deliver(message, sender), undefined);
    }
    assert.equal(background.port(), undefined);
  });

  // @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
  // @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
  test(target + ": a fill sends metadata, targets one document and acknowledges once", async () => {
    const background = loadBackground(target);
    background[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
    background.inject = (details) => [
      {
        frameId: 0,
        documentId: "document-1",
        result:
          details.args[0] === "prepare"
            ? { action: ORIGIN + "/session", fields: "both" }
            : details.args[0] === "check"
              ? "ready"
              : "filled",
      },
    ];
    await background.send("fill");
    const authenticate = await background.answer({ ok: true, result: { build: DESKTOP_BUILD } });
    assert.equal(authenticate.v, 4);
    assert.equal(authenticate.op, "authenticate");
    assert.equal(authenticate.role, "browser");
    // The build names this extension by its manifest version, inside the desktop's bounds.
    assert.equal(authenticate.build, "extension-0.1.0");
    assert.match(authenticate.build, /^[A-Za-z0-9.+_-]{1,128}$/);
    assert.equal((await background.send("state")).phase, "desktop_approval");
    const prepare = await background.answer({
      ok: true,
      result: { ticket: "synthetic-ticket" },
    });
    assert.deepEqual(
      { ...prepare, id: null, nonce: null },
      {
        v: 4,
        id: null,
        op: "prepare_fill",
        tab_id: 7,
        document_id: "document-1",
        origin: ORIGIN,
        action: ORIGIN + "/session",
        nonce: null,
        fields: "both",
      },
    );
    const redeem = await background.answer({
      ok: true,
      result: { username: "synthetic-user", password: "synthetic-password" },
    });
    assert.equal(redeem.ticket, "synthetic-ticket");
    const ack = await background.answer({ ok: true, result: {} });
    assert.deepEqual(
      { ...ack, id: null },
      {
        v: 4,
        id: null,
        op: "fill_ack",
        ticket: "synthetic-ticket",
        receipt: "received",
        outcome: "filled",
      },
    );
    assert.equal((await background.send("state")).phase, "filled");
    const steps = background.injections.map((call) => call.args[0]);
    assert.deepEqual(steps, ["prepare", "check", "check", "fill"]);
    const [probe, ...later] = background.injections;
    assert.deepEqual(JSON.parse(JSON.stringify(probe.target)), {
      tabId: 7,
      frameIds: [0],
    });
    for (const call of later) {
      assert.deepEqual(
        JSON.parse(JSON.stringify(call.target)),
        { tabId: 7, documentIds: ["document-1"] },
      );
      assert.equal(call.world, "ISOLATED");
      assert.equal(call.args[1], prepare.nonce);
    }
    // Only the final write carries the login, and nothing is stored.
    assert.deepEqual(
      background.injections.map((call) => call.args[3] !== null),
      [false, false, false, true],
    );
    assert.ok(background.storageLog.every(([, op]) => op !== "set"));
  });

  // @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
  // @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
  test(target + ": a login answer missing the user name or the password is refused for a both-fields request", async () => {
    for (const result of [
      { password: "synthetic-password" },
      { username: "synthetic-user" },
      {},
      { username: "synthetic-user", password: 1 },
    ]) {
      const background = loadBackground(target);
      background[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
      background.inject = (details) => [
        { frameId: 0, documentId: "d", result: details.args[0] === "prepare" ? { action: ORIGIN + "/session", fields: "both" } : "ready" },
      ];
      await background.send("fill");
      await background.answer({ ok: true, result: { build: DESKTOP_BUILD } });
      await background.answer({ ok: true, result: { ticket: "synthetic-ticket" } });
      await background.answer({ ok: true, result });
      // The ticket was already redeemed, so the refusal is reported as an unknown delivery.
      assert.equal((await background.send("state")).phase, "delivery_unknown");
      assert.ok(background.injections.every((call) => call.args[3] == null));
      assert.equal(background.port().sent.some((m) => m.op === "fill_ack"), false);
    }
  });

  // @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
  // @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
  test(target + ": a fill is refused when a guarantee cannot be met", async () => {
    const prepared = { action: ORIGIN + "/session", fields: "both" };
    for (const [setup, phase, requests] of [
      [(b) => (b.tab = { id: 7, url: "http://login.example.test/" }), "not_https", 0],
      [(b) => (b.tab = { id: 7 }), "not_https", 0],
      [(b) => (b.inject = () => [{ frameId: 0, documentId: "d", result: "cancelled_before_write" }]), "no_form", 0],
      [(b) => (b.inject = () => [{ frameId: 1, documentId: "d", result: prepared }]), "no_form", 0],
      // Without a document identifier the fill cannot be bound to one document.
      [(b) => (b.inject = () => [{ frameId: 0, result: prepared }]), "unsupported_browser", 0],
      // One browser reports a failed injection as a result that carries an error.
      [(b) => (b.inject = () => [{ frameId: 0, documentId: "d", error: { message: "synthetic" } }]), "injection_failed", 0],
      [(b) => delete b.local.pairBearer && delete b.session.pairBearer, "unpaired", 0],
    ]) {
      const background = loadBackground(target);
      background.local.pairBearer = BEARER;
      background.session.pairBearer = BEARER;
      setup(background);
      await background.send("fill");
      await background.settle();
      assert.equal((await background.send("state")).phase, phase);
      assert.equal(background.port().sent.length, requests);
      assert.equal(background.port().disconnected, true);
    }
    // The document changes while the desktop decides: nothing is redeemed.
    const background = loadBackground(target);
    background[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
    background.inject = (details) => [
      {
        frameId: 0,
        documentId: details.args[0] === "prepare" ? "document-1" : "document-2",
        result: details.args[0] === "prepare" ? prepared : "ready",
      },
    ];
    await background.send("fill");
    await background.answer({ ok: true, result: { build: DESKTOP_BUILD } });
    await background.answer({ ok: true, result: { ticket: "synthetic-ticket" } });
    assert.equal((await background.send("state")).phase, "document_changed");
    assert.deepEqual(
      background.port().sent.map((request) => request.op),
      ["authenticate", "prepare_fill"],
    );
  });

  // @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
  // @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
  test(target + ": a tab event ends a fill that waits for the desktop, and the popup closing does not", async () => {
    const prepared = { action: ORIGIN + "/session", fields: "both" };
    const events = [
      ["the tab navigates", (b) => b.tabUpdated(7, { status: "loading" })],
      ["the tab address changes", (b) => b.tabUpdated(7, { url: "https://other.example.test/" })],
      ["the tab is removed", (b) => b.tabRemoved(7)],
    ];
    const ignored = [
      ["another tab navigates", (b) => b.tabUpdated(8, { status: "loading" })],
      ["a title change", (b) => b.tabUpdated(7, { title: "x" })],
    ];
    for (const [name, event, ends] of [
      ...events.map((e) => [...e, true]),
      ...ignored.map((e) => [...e, false]),
    ]) {
      const background = loadBackground(target);
      background[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
      background.inject = () => [{ frameId: 0, documentId: "document-1", result: prepared }];
      await background.send("fill");
      await background.answer({ ok: true, result: { build: DESKTOP_BUILD } });
      assert.equal((await background.send("state")).phase, "desktop_approval", name);
      event(background);
      await background.settle();
      const now = await background.send("state");
      assert.equal(now.phase, ends ? "document_changed" : "desktop_approval", name);
      assert.equal(background.port().disconnected, ends, name);
      // Leave nothing running: the popup's own cancel ends the wait.
      await background.send("cancel");
    }
    // An event outside the approval wait changes nothing.
    const idle = loadBackground(target);
    idle.tabRemoved(7);
    assert.equal((await idle.send("state")).phase, "idle");
  });

  for (const fields of ["username", "password", "both"]) {
    // @see docs/specs/430-browser-fill/spec.md [FR-3] [FR-4] [NFR-2]
    // @see docs/specs/430-browser-fill/design.md [DES-FORM]
    test(target + ": exact fields and refusal checks for " + fields, async () => {
      const source = await pageFunctionSource(target);
      const setup = () => {
        const page = fakeDocument();
        if (fields === "both") page.forms.length = 0;
        else page.inner.controls = [page[fields]];
        const visit = vm.runInContext("(" + source + ")", page.context);
        return { page, visit };
      };
      const login = {};
      if (fields !== "username") login.password = "synthetic-password";
      if (fields !== "password") login.username = "synthetic-user";
      const { page, visit } = setup();
      assert.deepEqual({ ...visit("prepare", "n", ORIGIN, null) },
        { fields, action: fields === "both" ? ORIGIN : page.inner.action });
      assert.equal(visit("fill", "n", ORIGIN, login), "filled");
      for (const key of ["username", "password"]) assert.equal(page[key].value, login[key] ?? "");
      for (const change of [
        p => (p.context.top = {}),
        p => (p.context.location.protocol = "http:"),
        p => (p.inner.controls[0].getClientRects = () => []),
        p => (p.inner.controls[0].matches = () => true),
        p => (p.inner.controls[0].autocomplete = "new-password"),
        p => (p.inner.controls[0].autocomplete = "one-time-code"),
        p => (p.inner.controls[0].hasAttribute = () => true),
        p => (p.inner.controls[0] = new p.HTMLInputElement(p.inner.controls[0].type, "")),
      ]) {
        const { page, visit } = setup();
        assert.equal(visit("prepare", "n", ORIGIN, null).fields, fields);
        change(page);
        assert.equal(visit("check", "n", ORIGIN, null), "cancelled_before_write");
        assert.equal(visit("fill", "n", ORIGIN, login), "cancelled_before_write");
        assert.equal(page.username.value + page.password.value, "");
      }
    });

    test(target + ": the native answer must match " + fields, async () => {
      const bg = loadBackground(target);
      bg[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
      bg.inject = ({ args }) => [{ frameId: 0, documentId: "doc", result:
        args[0] === "prepare" ? { fields, action: ORIGIN } : "ready" }];
      await bg.send("fill");
      await bg.answer({ ok: true, result: { build: DESKTOP_BUILD } });
      const request = await bg.answer({ ok: true, result: { ticket: "synthetic-ticket" } });
      assert.equal(request.fields, fields);
      const result = fields === "both" ? { username: "sample" } : { username: "sample", password: "sample" };
      await bg.answer({ ok: true, result });
      assert.equal((await bg.send("state")).phase, "delivery_unknown");
      assert.ok(bg.injections.every(call => call.args[3] === null));
    });
  }

  test(target + ": an additional one-time code control blocks every step", async () => {
    const source = await pageFunctionSource(target);
    for (const loose of [true, false]) {
      for (const type of ["tel", "number"]) {
        const page = fakeDocument();
        if (loose) page.forms.length = 0;
        const extra = new page.HTMLInputElement(type, "");
        page.inner.controls.push(extra);
        const visit = vm.runInContext("(" + source + ")", page.context);
        assert.equal(visit("prepare", "n", ORIGIN, null).fields, "both");
        extra.autocomplete = "section-login one-time-code";
        assert.equal(visit("check", "n", ORIGIN, null), "cancelled_before_write");
        assert.equal(visit("prepare", "next", ORIGIN, null), "cancelled_before_write");
      }
    }
  });

  test(target + ": the bundled page function is self-contained and reads shadowed form properties through the prototype", async () => {
    const source = await pageFunctionSource(target);
    // Firefox rejects method syntax, and both browsers run only this text in the page.
    assert.match(source, /^function\b/);
    const login = { username: "synthetic-user", password: "synthetic-password" };
    for (const shadowed of [false, true]) {
      const page = fakeDocument({ shadowed });
      const visit = vm.runInContext("(" + source + ")", page.context);
      assert.equal(visit("check", "n1", ORIGIN, null), "cancelled_before_write");
      assert.deepEqual(
        { ...visit("prepare", "n1", ORIGIN, null) },
        { action: ORIGIN + "/session", fields: "both" },
      );
      assert.equal(visit("check", "other", ORIGIN, null), "cancelled_before_write");
      assert.equal(visit("check", "n1", ORIGIN, null), "ready");
      assert.equal(visit("check", "n1", "https://other.example.test", null), "cancelled_before_write");
      assert.equal(visit("fill", "n1", ORIGIN, login), "filled");
      assert.equal(page.username.value, "synthetic-user");
      assert.equal(page.password.value, "synthetic-password");
      assert.deepEqual(page.username.events, ["input", "change"]);
      // The saved nodes are single use.
      assert.equal(visit("fill", "n1", ORIGIN, login), "cancelled_before_write");
    }
    for (const change of [
      (page) => (page.inner.action = ORIGIN + "/different"),
      (page) => (page.inner.controls[0] = new page.HTMLInputElement("text", "username")),
      (page) => (page.context.document.visibilityState = "hidden"),
      (page) => (page.context.top = {}),
    ]) {
      const page = fakeDocument({ shadowed: true });
      const visit = vm.runInContext("(" + source + ")", page.context);
      assert.ok(visit("prepare", "n2", ORIGIN, null).action);
      change(page);
      assert.equal(visit("fill", "n2", ORIGIN, login), "cancelled_before_write");
      assert.equal(page.username.value + page.password.value, "");
    }
    // A cross-origin action hidden behind a shadowing control is still read and refused.
    const page = fakeDocument({ shadowed: true });
    page.inner.action = "https://different.invalid/collect";
    const visit = vm.runInContext("(" + source + ")", page.context);
    assert.equal(visit("prepare", "n3", ORIGIN, null), "cancelled_before_write");
  });

  test(target + ": a formaction the form's own control list misses still refuses the form", async () => {
    const source = await pageFunctionSource(target);
    const own = ORIGIN + "/session";
    const cases = [
      ["an image button inside the form", (page, to) => (page.form.inside = [page.control({ formaction: to })])],
      [
        "a control outside the form that names it",
        (page, to) => {
          page.form.attrs.id = "login";
          page.claimed.push(page.control({ formaction: to, form: "login" }));
        },
      ],
    ];
    for (const [name, place] of cases) {
      for (const to of ["https://different.invalid/collect", ORIGIN + "/other", "https://[", own + "@x"]) {
        const page = fakeDocument();
        place(page, to);
        const visit = vm.runInContext("(" + source + ")", page.context);
        assert.equal(visit("prepare", "n1", ORIGIN, null), "cancelled_before_write", name + " " + to);
      }
      // The form's own action is not a different destination.
      const page = fakeDocument();
      place(page, own);
      const visit = vm.runInContext("(" + source + ")", page.context);
      assert.deepEqual({ ...visit("prepare", "n2", ORIGIN, null) }, { action: own, fields: "both" }, name);
    }
    // A control that names another form does not count against this one.
    const page = fakeDocument();
    page.form.attrs.id = "login";
    page.claimed.push(page.control({ formaction: "https://different.invalid/", form: "other" }));
    const visit = vm.runInContext("(" + source + ")", page.context);
    assert.ok(visit("prepare", "n3", ORIGIN, null).action);
  });

  test(target + ": the page function lists forms through the prototype and skips a form whose action cannot be parsed", async () => {
    const source = await pageFunctionSource(target);
    const login = { username: "synthetic-user", password: "synthetic-password" };
    // An element named "forms" replaces document.forms with a list the page chose: here
    // a decoy form that would otherwise be the one filled.
    {
      const page = fakeDocument();
      const decoy = page.addForm(ORIGIN + "/decoy");
      page.forms.pop();
      Object.defineProperty(page.context.document, "forms", { value: [decoy] });
      const visit = vm.runInContext("(" + source + ")", page.context);
      assert.deepEqual(
        { ...visit("prepare", "n1", ORIGIN, null) },
        { action: ORIGIN + "/session", fields: "both" },
      );
      assert.equal(visit("fill", "n1", ORIGIN, login), "filled");
      assert.equal(page.username.value, "synthetic-user");
      assert.equal(page.password.value, "synthetic-password");
    }
    // Shadowing cannot hide a second login form either: two candidates stay ambiguous.
    {
      const page = fakeDocument();
      page.addForm(ORIGIN + "/second");
      Object.defineProperty(page.context.document, "forms", { value: [page.forms[0]] });
      const visit = vm.runInContext("(" + source + ")", page.context);
      assert.equal(visit("prepare", "n2", ORIGIN, null), "cancelled_before_write");
    }
    // A shadowing value that is not a list at all changes nothing.
    {
      const page = fakeDocument();
      Object.defineProperty(page.context.document, "forms", { value: { name: "forms" } });
      const visit = vm.runInContext("(" + source + ")", page.context);
      assert.ok(visit("prepare", "n3", ORIGIN, null).action);
    }
    for (const unparseable of ["", "https://[", "//", "not a url"]) {
      // One form with an action the URL parser refuses does not make the visit throw,
      // and the login form beside it is still found and filled.
      const page = fakeDocument();
      page.addForm(unparseable);
      const visit = vm.runInContext("(" + source + ")", page.context);
      assert.deepEqual(
        { ...visit("prepare", "n4", ORIGIN, null) },
        { action: ORIGIN + "/session", fields: "both" },
        JSON.stringify(unparseable),
      );
      assert.equal(visit("check", "n4", ORIGIN, null), "ready");
      assert.equal(visit("fill", "n4", ORIGIN, login), "filled");
      // Alone, that form is not a candidate, at every step.
      const alone = fakeDocument();
      alone.inner.action = unparseable;
      const only = vm.runInContext("(" + source + ")", alone.context);
      for (const step of ["prepare", "check", "fill"])
        assert.equal(only(step, "n5", ORIGIN, login), "cancelled_before_write");
      assert.equal(alone.username.value + alone.password.value, "");
    }
    // The action becomes unparseable after the probe: the fill writes nothing.
    const page = fakeDocument();
    const visit = vm.runInContext("(" + source + ")", page.context);
    assert.ok(visit("prepare", "n6", ORIGIN, null).action);
    page.inner.action = "https://[";
    assert.equal(visit("fill", "n6", ORIGIN, login), "cancelled_before_write");
    assert.equal(page.username.value + page.password.value, "");
  });
}

// The leak matrix needs a browser and the desktop. Its scanner and controls are plain
// functions, so their verdicts are checked here on every run.
test("leak markers have three forms that cannot be mistaken for each other", () => {
  const run = leak.makeRun();
  const markers = leak.allMarkers(run);
  assert.equal(markers.length, 6);
  assert.equal(new Set(markers.concat(run.control, run.absent)).size, 8);
  for (const raw of markers) {
    const forms = leak.representations(raw);
    assert.notEqual(forms.raw, forms.url);
    assert.notEqual(forms.raw, forms.base64);
    assert.deepEqual(leak.scan("a " + forms.raw + " b", raw), ["raw", "fragment"]);
    assert.deepEqual(leak.scan("?q=" + forms.url, raw), ["url", "fragment"]);
    assert.deepEqual(leak.scan(forms.base64, raw), ["base64"]);
    assert.deepEqual(leak.scan(forms.base64url, raw), ["base64"]);
    // Two bytes per character, as some stores keep text.
    assert.deepEqual(
      leak.scan(Buffer.from(forms.raw, "utf16le").toString("latin1"), raw),
      ["raw", "fragment"],
    );
    assert.deepEqual(leak.scan("nothing of interest", raw), []);
    assert.equal(leak.redact("saw " + forms.url + " and " + forms.raw, [raw]), "saw [marker] and [marker]");
  }
  assert.throws(() => leak.checkMarker("plainmarker"));
  assert.throws(() => leak.checkMarker("0123456789abcdef01234567"));
});

test("a leak verdict needs a connected collector and a detected control", () => {
  const run = leak.makeRun();
  const control = leak.representations(run.control);
  const live = ["raw", "url", "base64"];
  const planted = live.map((form) => "tag: " + control[form]).join("\n");
  assert.deepEqual(
    [leak.judge(planted, run, { live }).scan, leak.judge(planted, run, { live }).control],
    ["clean", "control detected"],
  );
  assert.equal(leak.judge(planted, run, { live, prefix: "tag: " }).control, "control detected");
  // The control is on another surface's lines only.
  assert.equal(leak.judge(planted, run, { live, prefix: "other: " }).control, "control missed");
  // One form of the control never arrived.
  assert.equal(leak.judge(control.raw + "\n" + control.url, run, { live }).control, "control missed");
  // A collector that returned nothing, or whose connection was not shown, is not a pass.
  assert.equal(leak.judge(undefined, run, { live }).control, "not captured");
  assert.equal(leak.judge("some text", run, { proof: false }).control, "not captured");
  assert.equal(leak.judge("some text", run).control, "not captured");
  // A scanner that also reports a marker nobody planted proves nothing.
  assert.equal(leak.judge(planted + run.absent, run, { live }).control, "control missed");
  for (const scenario of leak.SCENARIOS)
    for (const field of ["username", "password"])
      for (const form of live) {
        const text = planted + "\n" + leak.representations(run.cases[scenario][field])[form];
        assert.equal(leak.judge(text, run, { live }).scan, "LEAK");
      }

  const ledger = new leak.Ledger();
  ledger.record("b", "allow", "s1", "clean", "control detected");
  ledger.record("b", "allow", "s2", "pass", "n/a");
  assert.equal(ledger.failed.length, 0);
  ledger.record("b", "allow", "s3", "clean", "control missed");
  ledger.record("b", "deny", "s4", "not scanned", "not captured");
  ledger.record("b", "deny", "s5", "LEAK", "control detected");
  assert.deepEqual(ledger.failed.map((row) => row.surface), ["s3", "s4", "s5"]);
  assert.equal(ledger.render().split("\n").length, 7);
});


test("the CLI diagnostics collector requires a live paired project and both output streams", () => {
  const facts = { desktop: "reachable", access: "enabled", vault: "unlocked", pair: "paired" };
  const ready = { status: 0, stderr: "", stdout: JSON.stringify({
    ...facts, project: "/synthetic/project", environment: null, ready: true, error: null, next_step: null,
    aliases: [{ name: "probe", key: "PROBE", state: "ready" }],
  }) };
  const alias = "control_fresh";
  const missing = { status: 3, stderr: "Not bound: " + alias + ".", stdout: JSON.stringify({
    ...facts, project: "/synthetic/project", environment: "unbound", ready: false,
    error: "missing_binding", next_step: "Bind " + alias + " in OxideVault.",
    aliases: [{ name: alias, key: "PROBE", state: "missing" }],
  }) };
  assert.ok(leak.verifyCli(ready, missing, alias));
  assert.equal(leak.verifyCli({ ...ready, status: 1 }, missing, alias), false);
  assert.equal(leak.verifyCli({ ...ready, stdout: "cannot open template" }, missing, alias), false);
  assert.equal(leak.verifyCli(ready, { ...missing, stderr: "" }, alias), false);
  assert.equal(leak.verifyCli(ready, missing, "control_stale"), false);
  assert.equal(leak.verifyCli({ ...ready, stdout: ready.stdout.replace('"paired"', '"unpaired"') }, missing, alias), false);
});

test("Firefox BiDi rejects pending commands on disconnect and times out a missing reply", async () => {
  const socket = new EventTarget();
  const sent = [];
  socket.send = (text) => sent.push(JSON.parse(text));
  const { call } = firefoxCommands(socket, 100);
  const reply = (id, result) => socket.dispatchEvent(new MessageEvent("message", {
    data: JSON.stringify({ type: "success", id, result }),
  }));
  const first = call("script.evaluate");
  reply(sent[0].id, { answer: 7 });
  assert.deepEqual(await first, { answer: 7 });

  await assert.rejects(call("browsingContext.navigate"), /timed out during browsingContext.navigate/);
  reply(sent[1].id, {});
  const pending = [call("script.evaluate"), call("script.callFunction")];
  socket.dispatchEvent(new Event("close"));
  await Promise.all(pending.map((request) => assert.rejects(request, /closed its remote connection/)));
  await assert.rejects(call("session.new"), /closed its remote connection/);
});

test("the Firefox wrapper requires Cargo to report the exact completed matrix", {
  skip: process.platform === "win32",
}, (t) => {
  const dir = fs.mkdtempSync(path.join(tmpdir(), "firefox-runner-"));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const browser = path.join(dir, "firefox");
  const cargo = path.join(dir, "cargo");
  fs.writeFileSync(browser, "#!/bin/sh\necho 'Mozilla Firefox 153.0'\n", { mode: 0o700 });
  fs.writeFileSync(cargo, "#!/bin/sh\necho \"$FIXTURE_CARGO_OUTPUT\"\nexit \"$FIXTURE_CARGO_STATUS\"\n", { mode: 0o700 });
  const matrix = "test firefox_leak_matrix_through_the_desktop ... ok";
  for (const [output, status, expected] of [
    ["running 0 tests", 0, 77],
    ["test another_test ... ok", 0, 77],
    [matrix, 1, 1],
    [matrix, 0, 0],
  ]) {
    const result = spawnSync(process.execPath, [path.join(import.meta.dirname, "firefox-leak.mjs")], {
      encoding: "utf8",
      env: {
        PATH: dir,
        FIREFOX_EXECUTABLE: browser,
        FIXTURE_CARGO_OUTPUT: output,
        FIXTURE_CARGO_STATUS: String(status),
      },
    });
    assert.equal(result.status, expected, result.stderr);
  }
});

// ---- Task 7.6: popup icons, states, failure map, countdown, cancel and text safety ----

const SIZES = [16, 32, 48, 128];
// The popup's pure state function and text table run from source: they import no browser API.
const { describe, isMapped, clock, APPROVAL_SECONDS } = await import("../lib/state.ts");
const { ENTRIES } = await import("../lib/messages.ts");
const { NATIVE_ERRORS } = await import("../lib/protocol.ts");
const SECURE = { secure: true, host: "127.0.0.1:8443" };
const view = (phase, { paired = true, page = SECURE, elapsed = 0, code } = {}) =>
  describe({ report: { paired, phase, ...(code ? { code } : {}), since: 0 }, page, now: elapsed * 1000, session: false });

for (const target of targets) {
  test(target + ": the manifest lists every icon size and each file is a PNG of that size", () => {
    const manifest = readManifest(target);
    const directory = outputDirectory(target);
    assert.deepEqual(Object.keys(manifest.icons).map(Number), SIZES);
    assert.deepEqual(manifest.action.default_icon, manifest.icons);
    for (const size of SIZES) {
      const file = path.join(directory, manifest.icons[size]);
      const bytes = fs.readFileSync(file);
      assert.deepEqual([...bytes.subarray(0, 8)], [137, 80, 78, 71, 13, 10, 26, 10]);
      assert.equal(bytes.readUInt32BE(16), size);
      assert.equal(bytes.readUInt32BE(20), size);
      // Metadata chunks can carry a URL, and the build check refuses any.
      assert.equal(bytes.includes("http"), false, file);
      const chunks = [];
      for (let at = 8; at < bytes.length; at += 12 + bytes.readUInt32BE(at))
        chunks.push(bytes.toString("latin1", at + 4, at + 8));
      assert.deepEqual(chunks.filter((t) => !["IHDR", "PLTE", "tRNS", "IDAT", "IEND"].includes(t)), []);
    }
    // The popup header uses a packaged icon.
    assert.match(
      fs.readFileSync(path.join(directory, "popup.html"), "utf8"),
      /<img class="logo" src="\/icons\/32\.png"/,
    );
  });

  test(target + ": the popup is one script and one stylesheet, built without innerHTML", () => {
    const directory = outputDirectory(target);
    const html = fs.readFileSync(path.join(directory, "popup.html"), "utf8");
    assert.equal([...html.matchAll(/<script /g)].length, 1);
    assert.equal([...html.matchAll(/<link rel="stylesheet"/g)].length, 1);
    for (const file of fs.readdirSync(path.join(directory, "chunks")))
      assert.doesNotMatch(
        fs.readFileSync(path.join(directory, "chunks", file), "utf8"),
        /innerHTML|outerHTML|insertAdjacentHTML|document\.write/,
      );
  });

  test(target + ": cancelling a waiting approval closes the helper connection", async () => {
    const background = loadBackground(target);
    background[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
    background.inject = (details) => [
      { frameId: 0, documentId: "d", result: details.args[0] === "prepare" ? { action: ORIGIN + "/session", fields: "both" } : "ready" },
    ];
    await background.send("fill");
    await background.answer({ ok: true, result: { build: DESKTOP_BUILD } });
    await background.settle();
    const waiting = await background.send("state");
    assert.equal(waiting.phase, "desktop_approval");
    // The report carries when the wait began, and nothing that could name a login.
    assert.deepEqual(Object.keys(JSON.parse(JSON.stringify(waiting))).sort(), ["paired", "phase", "since"]);
    assert.ok(Number.isInteger(waiting.since) && Math.abs(Date.now() - waiting.since) < 5000);
    const reopened = describe({ report: { ...waiting, since: Date.now() - 20_000 }, page: SECURE, now: Date.now(), session: false });
    assert.ok(reopened.countdown.remaining <= 40.5 && reopened.countdown.remaining > 39);
    const port = background.port();
    assert.equal(port.disconnected, false);
    const ended = await background.send("cancel");
    assert.equal(ended.phase, "cancelled");
    assert.equal("since" in ended, false);
    assert.equal(port.disconnected, true);
    assert.equal(port.sent.some((m) => m.op === "redeem_fill"), false);
  });
}

test("every state of the design has the stated heading, explanation, primary action and hint", () => {
  const expected = [
    ["not_paired", { paired: false }, "Not paired", "This browser is not paired with OxideVault yet.", "Pair with desktop", "First choose Pair browser in OxideVault › Local access."],
    ["unavailable", {}, "Not connected", "OxideVault is not running, its vault is locked, or local access is off.", "Try again", "Open OxideVault, unlock the vault and turn on Local access, then try again."],
    ["compare", { code: "482917" }, "Compare the code", "Is it the same in OxideVault?", "Codes match", "Confirm only if both codes are identical."],
    ["ready", {}, "Ready to fill", "Ask OxideVault for the login this page needs.", "Fill this login", "You choose the login and approve in OxideVault."],
    ["desktop_approval", {}, "Waiting for approval", "Choose the login in OxideVault.", "Cancel", "Keep this page visible. You can close this window; the request stays open."],
    ["filled", {}, "Filled", "The approved fields were filled. Nothing was submitted.", "Close", "Check the page, then submit the form yourself."],
    ["no_form", {}, "No login form on this page", "This page needs one unambiguous login step with visible, writable fields.", "Try again", "Open the login page, then choose Fill this login."],
    ["not_https", {}, "This page is not HTTPS", "OxideVault fills logins on HTTPS pages only.", "Close", "Open the HTTPS login page, then open this popup again."],
    ["denied", {}, "Denied", "OxideVault declined the request. Nothing was shared with this browser.", "Try again", "Ask again if you want to try once more."],
    ["expired", {}, "Expired", "The request was not approved in time.", "Try again", "Approve in OxideVault within 60 seconds."],
    ["document_changed", {}, "The page changed, so nothing was filled", "The login form changed while you were approving.", "Try again", "Check that you are on the right page, then choose Fill this login again."],
    ["locked", {}, "Not connected", "OxideVault is not running, its vault is locked, or local access is off.", "Try again", "Open OxideVault, unlock the vault and turn on Local access, then try again."],
  ];
  for (const [phase, options, heading, explanation, primary, hint] of expected) {
    const shown = phase === "not_paired" ? view("idle", options) : view(phase, options);
    assert.equal(shown.id, phase);
    assert.equal(shown.heading, heading, phase);
    assert.equal(shown.explanation, explanation, phase);
    assert.equal(shown.primary.label, primary, phase);
    assert.equal(shown.hint, hint, phase);
  }
  // The code is shown only while comparing, as one block.
  assert.equal(view("compare", { code: "482917" }).code, "482917");
  assert.equal(view("idle").code, null);
  // The retry action depends on pairing: an unpaired browser is sent to pair, never to fill.
  assert.equal(view("expired", { paired: false }).primary.op, "pair");
  assert.equal(view("expired").primary.op, "fill");
  // A secure page that the background has not yet reported on shows Ready; a plain one does not.
  assert.equal(view("idle").id, "ready");
  assert.equal(view("idle", { page: { secure: false, host: "plain.example.test" } }).id, "not_https");
  assert.equal(view("idle", { page: null }).id, "ready");
  // A background that does not answer is a named state with a next step.
  const silent = describe({ report: null, page: null, now: 0, session: false });
  assert.equal(silent.id, "background_unavailable");
  assert.equal(silent.primary.op, "state");
  // The session-storage note applies to the paired state only.
  assert.match(describe({ report: { paired: true, phase: "paired" }, page: null, now: 0, session: true }).explanation, /until it restarts/);
});

/** Every code or phase word the background and the native layer can produce. */
function failureCodes() {
  const codes = new Set(NATIVE_ERRORS);
  const sources = ["entrypoints/background.ts", "lib/native.ts"].map((file) =>
    fs.readFileSync(new URL("../" + file, import.meta.url), "utf8"),
  );
  for (const source of sources)
    for (const pattern of [
      /new Error\("([a-z_]+)"\)/g,
      /\bend\((?:ctx, )?"([a-z_]+)"/g,
      /\blast = "([a-z_]+)"/g,
      /\bphase: "([a-z_]+)"/g,
      /\bbegin\("([a-z_]+)"\)/g,
      /\bphase = "([a-z_]+)"/g,
      /"([a-z_]+)",?\s*\]\.includes\(code\)/g,
    ])
      for (const [, code] of source.matchAll(pattern)) codes.add(code);
  for (const outcome of ["filled", "cancelled_before_write", "unknown"]) codes.add(outcome);
  codes.add("native_error");
  // `idle` is the start phase: it picks Not paired or Ready from the pairing, not a failure.
  codes.delete("idle");
  for (const code of [
    "unsupported_version", "unpaired", "wrong_capability", "busy", "locked", "disabled",
    "suspended", "missing_binding", "denied", "cancelled", "expired", "unavailable",
    "delivery_unknown", "no_form", "not_https", "native_unavailable", "document_changed",
    "storage_unavailable", "unsupported_browser", "injection_failed", "invalid_response",
  ])
    assert.ok(codes.has(code), "the scan must find " + code);
  return [...codes].sort();
}

test("every code the fill path can return maps to a named state with a next step", () => {
  const codes = failureCodes();
  assert.ok(codes.length >= 25, "found " + codes.length + " codes");
  const unmapped = codes.filter((code) => !isMapped(code));
  assert.deepEqual(unmapped, [], "unmapped codes: " + unmapped.join(", "));
  for (const code of [...codes, "wrong_origin", "timeout"]) {
    for (const paired of [true, false]) {
      const shown = view(code, { paired });
      assert.equal(shown.id, code);
      assert.ok(shown.heading.length > 0 && shown.explanation.length > 0 && shown.hint.length > 0 && shown.primary.label.length > 0, code);
      // No state shows a raw code alone.
      for (const text of [shown.heading, shown.explanation, shown.hint])
        assert.doesNotMatch(text, /\b[a-z]+_[a-z_]+\b/, code + ": " + text);
      assert.notEqual(shown.heading, code);
      assert.notEqual(shown.explanation, shown.heading);
    }
  }
  // A word nobody mapped is still a named state with a next step, not a raw code.
  const stray = view("some_new_code");
  assert.equal(stray.id, "unrecognised");
  assert.doesNotMatch(stray.heading + stray.explanation + stray.hint, /some_new_code/);
  for (const id of Object.keys(ENTRIES)) assert.ok(view(id).primary.label.length > 0, id);
});

test("the popup shows the remaining time of the 60 second approval window", () => {
  assert.equal(APPROVAL_SECONDS, 60);
  assert.equal(view("desktop_approval").countdown.label, "1:00 left");
  assert.equal(view("desktop_approval", { elapsed: 18 }).countdown.label, "0:42 left");
  assert.equal(view("desktop_approval", { elapsed: 18.2 }).countdown.remaining.toFixed(1), "41.8");
  assert.equal(view("desktop_approval", { elapsed: 75 }).countdown.label, "0:00 left");
  assert.equal(view("desktop_approval", { elapsed: -5 }).countdown.remaining, 60);
  assert.equal(clock(59.2), "1:00");
  for (const phase of ["checking", "compare", "filled", "locked"])
    assert.equal(view(phase).countdown, null, phase);
});

test("no state can carry a user name, a password or an entry title", () => {
  const markers = ["synthetic-user", "synthetic-password", "synthetic-ticket", "Synthetic Entry Title"];
  for (const id of Object.keys(ENTRIES)) {
    const shown = view(id, { code: "123456" });
    const text = JSON.stringify(shown);
    for (const marker of markers) assert.equal(text.includes(marker), false, id);
    assert.equal(shown.code, id === "compare" ? "123456" : null);
  }
  // The input type has no member that could carry a login.
  const input = fs
    .readFileSync(new URL("../lib/state.ts", import.meta.url), "utf8")
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("//"))
    .join("\n");
  assert.doesNotMatch(input, /\b(username|password)\b/);
});

test("the popup source sets text with textContent and never builds markup", () => {
  for (const file of ["entrypoints/popup/main.ts", "lib/state.ts", "lib/messages.ts"])
    assert.doesNotMatch(
      fs.readFileSync(new URL("../" + file, import.meta.url), "utf8"),
      /innerHTML|outerHTML|insertAdjacentHTML|document\.write/,
      file,
    );
});

test("the popup adds no dependency and the stylesheet is the only one", () => {
  const manifest = JSON.parse(fs.readFileSync(new URL("../package.json", import.meta.url), "utf8"));
  assert.deepEqual(Object.keys(manifest.dependencies ?? {}), []);
  assert.deepEqual(Object.keys(manifest.devDependencies).sort(), ["typescript", "vite", "wxt"]);
  const lock = JSON.parse(fs.readFileSync(new URL("../package-lock.json", import.meta.url), "utf8"));
  assert.ok(Object.keys(lock.packages).length <= 175, "the lockfile must not grow");
  assert.deepEqual(
    fs.readdirSync(new URL("../entrypoints/popup/", import.meta.url)).sort(),
    ["index.html", "main.ts", "style.css"],
  );
});
