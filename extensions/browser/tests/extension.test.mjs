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
const ORIGIN = "https://login.example.test";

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
  class HTMLFormElement {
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
  class Document {
    get forms() {
      return forms;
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
  return { context, inner, username, password, HTMLInputElement, forms, addForm };
}

for (const target of targets) {
  const manifest = readManifest(target);

  test(target + ": ordinary pages cannot call or monitor the extension", () => {
    assert.equal(manifest.manifest_version, 3);
    assert.deepEqual(manifest.permissions.toSorted(), [
      "activeTab",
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
    assert.deepEqual(manifest.action, {
      default_title: "OxideVault",
      default_popup: "popup.html",
    });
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
    assert.doesNotMatch(policy, /unsafe|https?:|wss?:|\*|blob:|data:/);
    const directory = outputDirectory(target);
    const popup = fs.readFileSync(path.join(directory, "popup.html"), "utf8");
    for (const [, reference] of popup.matchAll(/(?:src|href)="([^"]*)"/g)) {
      assert.match(reference, /^\/(chunks|assets)\//);
      assert.ok(fs.existsSync(path.join(directory, reference)));
    }
    assert.doesNotMatch(popup, /<script(?![^>]*\bsrc=)/);
  });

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
      { v: 2, id: null, op: "pair_begin", role: "browser" },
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

  test(target + ": only the matching v2 response completes its outstanding operation", async () => {
    for (const [reply, phase] of [
      [(id) => ({ v: 2, id: id + "-stale", ok: true, result: { code: "123456" } }), "invalid_response"],
      [(id) => ({ v: 1, id, ok: true, result: { code: "123456" } }), "invalid_response"],
      [(id) => ({ v: 2, id, ok: true, result: ["123456"] }), "invalid_response"],
      [(id) => ({ v: 2, id, ok: true, result: { code: "12345x" } }), "invalid_response"],
      [(id) => ({ v: 2, id, ok: false, code: "synthetic backend details" }), "native_error"],
      [(id) => ({ v: 2, id, ok: false, code: "unsupported_version" }), "unsupported_version"],
      [(id) => ({ v: 2, id, ok: false, code: "locked" }), "locked"],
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

  test(target + ": a fill sends metadata, targets one document and acknowledges once", async () => {
    const background = loadBackground(target);
    background[target === "firefox" ? "session" : "local"].pairBearer = BEARER;
    background.inject = (details) => [
      {
        frameId: 0,
        documentId: "document-1",
        result:
          details.args[0] === "prepare"
            ? { action: ORIGIN + "/session" }
            : details.args[0] === "check"
              ? "ready"
              : "filled",
      },
    ];
    await background.send("fill");
    const authenticate = await background.answer({ ok: true, result: {} });
    assert.equal(authenticate.op, "authenticate");
    assert.equal(authenticate.role, "browser");
    assert.equal((await background.send("state")).phase, "desktop_approval");
    const prepare = await background.answer({
      ok: true,
      result: { ticket: "synthetic-ticket" },
    });
    assert.deepEqual(
      { ...prepare, id: null, nonce: null },
      {
        v: 2,
        id: null,
        op: "prepare_fill",
        tab_id: 7,
        document_id: "document-1",
        origin: ORIGIN,
        action: ORIGIN + "/session",
        nonce: null,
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
        v: 2,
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

  test(target + ": a fill is refused when a guarantee cannot be met", async () => {
    const prepared = { action: ORIGIN + "/session" };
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
    await background.answer({ ok: true, result: {} });
    await background.answer({ ok: true, result: { ticket: "synthetic-ticket" } });
    assert.equal((await background.send("state")).phase, "document_changed");
    assert.deepEqual(
      background.port().sent.map((request) => request.op),
      ["authenticate", "prepare_fill"],
    );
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
        { action: ORIGIN + "/session" },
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
        { action: ORIGIN + "/session" },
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
        { action: ORIGIN + "/session" },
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
    ...facts, environment: null, ready: true, aliases: [{ name: "probe", state: "ready" }],
  }) };
  const alias = "control_fresh";
  const missing = { status: 3, stderr: "Not bound: " + alias + ".", stdout: JSON.stringify({
    ...facts, environment: "unbound", ready: false, aliases: [{ name: alias, state: "missing" }],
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
