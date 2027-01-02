// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// Leak qualification shared by every browser harness: synthetic markers, the scanner, the
// positive controls, the surface collectors and the result table.
//
// Nothing here prints a marker. A marker is compared in memory, and a result names only
// the browser, the scenario, the surface and the outcome.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs/promises";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { isDeepStrictEqual } from "node:util";

export const SCENARIOS = ["allow", "deny", "navigation"];
/** The popup phase each scenario ends in, and the outcome the desktop history records. */
export const EXPECTED = {
  allow: { phase: "filled", outcome: "delivered" },
  deny: { phase: "denied", outcome: "denied" },
  navigation: { phase: "document_changed", outcome: "cancelled" },
};
export const FORMS = ["raw", "url", "base64"];

/**
 * A marker with punctuation that percent-encoding rewrites, around a random part. Its raw,
 * percent-encoded and Base64 forms share no substring of useful length, so finding one form
 * says which one leaked. The random part alone is searched as well: it survives an escaping
 * this file does not model.
 */
export function makeMarker(tag) {
  assert.match(tag, /^[a-z]$/);
  const raw = "ovm+" + tag + "/" + randomBytes(12).toString("hex") + "& =end";
  checkMarker(raw);
  return raw;
}

export function representations(raw) {
  const base64 = Buffer.from(raw, "utf8").toString("base64");
  return {
    raw,
    url: encodeURIComponent(raw),
    base64,
    base64url: base64.replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, ""),
    fragment: /[0-9a-f]{24}/.exec(raw)?.[0] ?? "",
  };
}

/** Refuse a marker whose forms could be mistaken for each other. */
export function checkMarker(raw) {
  const forms = representations(raw);
  assert.equal(forms.fragment.length, 24, "the marker has a random part");
  for (const a of FORMS)
    for (const b of FORMS)
      if (a !== b)
        assert.equal(
          forms[a].includes(forms[b]),
          false,
          "the " + a + " and " + b + " forms of a marker must differ",
        );
  assert.equal(forms.base64.includes(forms.fragment), false);
}

// A file may hold text as two bytes per character. Files are read as one byte per
// character, so that encoding shows up with a zero byte after each one.
const wide = (text) => text.split("").join("\0");

/** The forms of `raw` present in `text`: a subset of raw, url, base64 and fragment. */
export function scan(text, raw) {
  const forms = representations(raw);
  const has = (needle) =>
    needle.length > 0 && (text.includes(needle) || text.includes(wide(needle)));
  const found = [];
  if (has(forms.raw)) found.push("raw");
  if (has(forms.url)) found.push("url");
  if (has(forms.base64) || has(forms.base64url)) found.push("base64");
  if (has(forms.fragment)) found.push("fragment");
  return found;
}

/** Replace every form of every marker in a message that is about to be printed. */
export function redact(text, markers) {
  let safe = String(text);
  for (const raw of markers)
    for (const form of Object.values(representations(raw)))
      if (form) safe = safe.replaceAll(form, "[marker]");
  return safe;
}

/** Distinct username and password markers for each scenario, and one control marker. */
export function makeRun() {
  const cases = {};
  for (const scenario of SCENARIOS)
    cases[scenario] = { username: makeMarker("u"), password: makeMarker("p") };
  const run = { cases, control: makeMarker("c"), absent: makeMarker("x") };
  const all = allMarkers(run).concat(run.control, run.absent);
  assert.equal(new Set(all).size, all.length, "markers are distinct");
  return run;
}

export function allMarkers(run) {
  return SCENARIOS.flatMap((s) => [run.cases[s].username, run.cases[s].password]);
}

/**
 * The fixture page. It has the login form, a search form and a free text box that must stay
 * empty, and a script that counts input and submit events. The counts are kept in the
 * tab's session storage so that a document which was navigated away can still be judged.
 */
export const FIXTURE_HTML = [
  "<!doctype html><meta charset=utf-8><title>Synthetic sign-in</title>",
  '<p id="note">Synthetic sign-in fixture</p>',
  '<form action="/search"><input id="search" type="search" name="q"></form>',
  '<textarea id="notes" name="notes"></textarea>',
  '<form id="login" action="/session" method="post">',
  '<input id="csrf" type="hidden" name="csrf" value="fixed">',
  '<input id="username" name="username" autocomplete="username">',
  '<input id="password" name="password" type="password" autocomplete="current-password">',
  "<button>Sign in</button></form>",
  "<script>(() => {",
  "const key = 'ovFixture';",
  "const seen = JSON.parse(sessionStorage.getItem(key) || '{\"loads\":0,\"inputs\":0,\"changes\":0,\"submits\":0,\"dirty\":0}');",
  "const save = () => sessionStorage.setItem(key, JSON.stringify(seen));",
  "seen.loads++; save();",
  "addEventListener('input', () => { seen.inputs++; save(); }, true);",
  "addEventListener('change', () => { seen.changes++; save(); }, true);",
  "addEventListener('submit', () => { seen.submits++; save(); }, true);",
  "addEventListener('pagehide', () => {",
  "  if ([...document.querySelectorAll('input, textarea')].some((el) => el.value !== (el.id === 'csrf' ? 'fixed' : ''))) seen.dirty++;",
  "  save(); });",
  "})();</script>",
].join("");

const SNAPSHOT =
  "return { url: location.href, title: document.title," +
  " text: document.documentElement.innerText, html: document.documentElement.outerHTML," +
  " seen: JSON.parse(sessionStorage.getItem('ovFixture') || 'null')," +
  " controls: [...document.querySelectorAll('input, textarea, select')].map((el) => ({ id: el.id, type: el.type, value: el.value })) };";

const PLANT =
  "const p = document.createElement('p'); p.id = 'ov-control'; p.textContent = arg.lines.join(' ');" +
  " document.body.append(p); location.hash = arg.hash; return true;";

/**
 * A stand-in for the installed host that keeps its diagnostics. The browser owns the
 * host's standard error, so this script points it at a file, writes the control lines
 * there and then becomes the real host with the browser's own arguments. Standard output
 * is the native message channel and is left alone.
 */
export async function writeHostWrapper(directory, host, control) {
  const log = path.join(directory, "host-diagnostics.log");
  const wrapper = path.join(directory, "host-with-diagnostics");
  const forms = representations(control);
  const quote = (text) => {
    assert.equal(text.includes("'"), false);
    return "'" + text + "'";
  };
  await fs.writeFile(
    wrapper,
    [
      "#!/bin/sh",
      "exec 2>>" + quote(log),
      ...FORMS.map((form) => "printf '%s\\n' " + quote(forms[form]) + " >&2"),
      "exec " + quote(host) + ' "$@"',
      "",
    ].join("\n"),
    { mode: 0o700 },
  );
  return { wrapper, log };
}

/** Every regular file under `root` as one string of one character per byte. */
export async function readTree(root, skip = () => false) {
  let text = "";
  let files = 0;
  async function walk(directory) {
    for (const entry of await fs.readdir(directory, { withFileTypes: true })) {
      const full = path.join(directory, entry.name);
      if (skip(full)) continue;
      if (entry.isDirectory()) await walk(full);
      else if (entry.isFile()) {
        const bytes = await fs.readFile(full);
        if (bytes.length > 64 * 1024 * 1024)
          throw new Error("a captured file is too large to scan");
        text += "\n" + full + "\n" + bytes.toString("latin1");
        files++;
      }
    }
  }
  await walk(root);
  return { text, files };
}

/** Run the terminal client's status command against this run's profile and keep its output. */
function runCli(cli, accessRoot, scratch, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(cli, ["status", "--json", ...args], {
      cwd: scratch,
      env: {
        PATH: process.env.PATH,
        HOME: scratch,
        CFFIXED_USER_HOME: scratch,
        TMPDIR: scratch,
        OXIDEVAULT_ACCESS_DIR: accessRoot,
      },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk.toString("latin1")));
    child.stderr.on("data", (chunk) => (stderr += chunk.toString("latin1")));
    const timer = setTimeout(() => child.kill(), 10_000);
    child.on("error", reject);
    child.on("close", (status) => {
      clearTimeout(timer);
      if (status === null) reject(new Error("the terminal client did not finish"));
      else resolve({ status, stdout, stderr });
    });
  });
}

/** Verify actual CLI replies before treating either process stream as captured. */
export function verifyCli(ready, missing, alias) {
  const facts = { desktop: "reachable", access: "enabled", vault: "unlocked", pair: "paired" };
  // The project path and the next step are checked by type; every other member is exact.
  const rest = (text) => {
    const { project, next_step: nextStep, ...document } = JSON.parse(text);
    if (typeof project !== "string" || project === "") throw new Error("project");
    if (nextStep !== null && typeof nextStep !== "string") throw new Error("next step");
    return document;
  };
  try {
    return ready.status === 0 && ready.stderr === "" &&
      isDeepStrictEqual(rest(ready.stdout), {
        ...facts, environment: null, aliases: [{ name: "probe", key: "PROBE", state: "ready" }],
        ready: true, error: null,
      }) &&
      missing.status === 3 && missing.stderr.includes("Not bound: " + alias + ".") &&
      isDeepStrictEqual(rest(missing.stdout), {
        ...facts, environment: "unbound", aliases: [{ name: alias, key: "PROBE", state: "missing" }],
        ready: false, error: "missing_binding",
      });
  } catch {
    return false;
  }
}

export class Ledger {
  rows = [];
  /** `scan` is clean, LEAK, pass or FAIL. `control` is detected, missed or not captured. */
  record(browser, scenario, surface, scan, control, kind = "") {
    this.rows.push({ browser, scenario, surface, scan, control, kind });
  }
  get failed() {
    return this.rows.filter(
      (row) =>
        !["clean", "pass"].includes(row.scan) ||
        !["control detected", "n/a"].includes(row.control),
    );
  }
  render() {
    const head = ["browser", "scenario", "surface", "result", "positive control", "control kind"];
    const body = this.rows.map((r) => [r.browser, r.scenario, r.surface, r.scan, r.control, r.kind]);
    const widths = head.map((h, n) => Math.max(h.length, ...body.map((row) => row[n].length)));
    const line = (cells) => "| " + cells.map((c, n) => c.padEnd(widths[n])).join(" | ") + " |";
    return [line(head), line(widths.map((w) => "-".repeat(w))), ...body.map(line)].join("\n");
  }
}

/**
 * Judge one capture. `live` lists the control forms that were planted on the real surface
 * and so must be found in the capture itself. `proof` is the other evidence that the
 * collector is connected, for a surface the harness cannot write to. Every collector must
 * also find each control form planted in a copy of its own capture.
 *
 * Forms: a string or file capture is searched for the raw, percent-encoded and Base64 forms.
 */
// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
export function judge(capture, run, { live = [], proof = live.length > 0, prefix = "" } = {}) {
  if (typeof capture !== "string" || !proof)
    return { scan: "not scanned", control: "not captured", kind: "" };
  const forms = representations(run.control);
  // A prefix ties a control line to the one surface it was written to, where two
  // surfaces could otherwise show each other's lines.
  const missed = live.filter((form) =>
    prefix ? !capture.includes(prefix + forms[form]) : !scan(capture, run.control).includes(form),
  );
  // A fresh scanner control is absent on all real surfaces, including ones already
  // carrying every live control. Each raw/encoded addition must be detected separately.
  const syntheticForms = representations(run.absent);
  const synthetic = FORMS.every((form) =>
    scan(capture + "\n" + syntheticForms[form], run.absent).includes(form),
  );
  // A scanner that reports a marker nobody planted proves nothing.
  const vacuous = scan(capture, run.absent).length > 0;
  const leaked = allMarkers(run).some((raw) => scan(capture, raw).length > 0);
  return {
    scan: leaked ? "LEAK" : "clean",
    control: missed.length === 0 && synthetic && !vacuous ? "control detected" : "control missed",
    kind: live.length > 0 ? "live: " + live.join(", ") + "; synthetic: all" : "synthetic; capture proven by content",
  };
}

async function settle(read, ready, limit = 6000) {
  const deadline = Date.now() + limit;
  let text;
  for (;;) {
    try {
      text = await read();
    } catch {
      text = undefined;
    }
    if ((typeof text === "string" && ready(text)) || Date.now() > deadline) return text;
    await delay(50);
  }
}

/** The last history snapshot's fill events, oldest first. */
async function fillEvents(accessRoot) {
  const log = await fs.readFile(path.join(accessRoot, "policy.log"), "utf8");
  const last = JSON.parse(log.trimEnd().split("\n").at(-1));
  return last.events.filter((event) => event.operation === "fill");
}

/**
 * Check the fixture page after one scenario, then every surface. `driver` is the browser
 * adapter from leak-drivers.mjs. `ordinal` counts the scenarios run so far, this one included.
 */
export async function inspect({ driver, scenario, ordinal, run, ledger, paths }) {
  const row = (surface, scanResult, control, kind) =>
    ledger.record(driver.name, scenario, surface, scanResult, control, kind);
  const { username, password } = run.cases[scenario];
  const origin = driver.origins[SCENARIOS.indexOf(scenario)];
  const before = await driver.inPage(SNAPSHOT);

  // What the page received.
  const value = (id) => before.controls.find((el) => el.id === id)?.value;
  const others = before.controls.filter(
    (el) => !["username", "password"].includes(el.id),
  );
  const othersUnchanged = others.length === 3 && value("csrf") === "fixed" &&
    others.every((el) => el.value === (el.id === "csrf" ? "fixed" : ""));
  const seen = before.seen ?? {};
  if (scenario === "allow") {
    row(
      "selected controls",
      value("username") === username &&
        value("password") === password &&
        othersUnchanged &&
        seen.inputs === 2 &&
        seen.changes === 2
        ? "pass"
        : "FAIL",
      "n/a",
      "both values once, in the chosen controls only",
    );
  } else {
    const empty =
      othersUnchanged && value("username") === "" && value("password") === "" &&
      seen.inputs === 0 &&
      seen.changes === 0 &&
      seen.dirty === 0;
    row(
      "selected controls",
      empty && (scenario !== "navigation" || (seen.loads === 2 && new URL(before.url).pathname === "/next"))
        ? "pass"
        : "FAIL",
      "n/a",
      scenario === "navigation" ? "no field filled in the old or the new document" : "no field filled",
    );
  }
  const mine = driver.requests.filter((r) => r.host === new URL(origin).host);
  const submitted =
    seen.submits !== 0 ||
    driver.requests.some((r) => r.method !== "GET" || r.url.startsWith("/session")) ||
    !mine.some((r) => r.method === "GET");
  row("form submission", submitted ? "FAIL" : "pass", "n/a", "the fixture server saw no request to the form action");

  // Plant the control on every surface the harness can write to, then capture.
  const control = representations(run.control);
  const lines = FORMS.map((form) => control[form]);
  let planted = {};
  const attempt = async (name, action) => {
    try {
      await action();
      planted[name] = true;
    } catch {
      planted[name] = false;
    }
  };
  const pagePrefix = "page-console-" + ordinal + ": ";
  const backgroundPrefix = "background-console-" + ordinal + ": ";
  const popupPrefix = "popup-console-" + ordinal + ": ";
  await attempt("pageConsole", () => driver.logInPage(lines.map((l) => pagePrefix + l)));
  await attempt("backgroundConsole", () => driver.logInBackground(lines.map((l) => backgroundPrefix + l)));
  await attempt("popupConsole", () => driver.logInPopup(lines.map((l) => popupPrefix + l)));
  await attempt("page", () => driver.inPage(PLANT, { lines, hash: control.url + "." + control.base64 }));
  await attempt("storage", () => driver.writeStorage({ ovLeakControl: lines }));

  const seenAll = (prefix) => (text) => lines.every((line) => text.includes(prefix + line));
  const surface = async (name, read, options = {}) => {
    let capture;
    try {
      capture = await read();
    } catch {
      capture = undefined;
    }
    const verdict = judge(capture, run, options);
    row(name, verdict.scan, verdict.control, verdict.kind);
  };

  const all = ["raw", "url", "base64"];
  // A console delivers in order. Once the control has arrived, so has everything before it.
  const pageConsole = await settle(() => driver.pageConsole(), seenAll(pagePrefix));
  await surface("page console", () => pageConsole, {
    live: all,
    proof: planted.pageConsole,
    prefix: pagePrefix,
  });
  for (const [name, prefix] of [["background", backgroundPrefix], ["popup", popupPrefix]]) {
    const ready = seenAll(prefix);
    const attributed = await settle(() => driver.extensionConsole(name), ready);
    // A control must arrive through its source. Also scan all add-on messages for
    // leaks, including errors from a document that closed before it was identified.
    await surface("extension " + name + " console", async () =>
      typeof attributed === "string" && ready(attributed) ? driver.extensionConsole() : attributed, {
      live: all, proof: planted[name + "Console"], prefix,
    });
  }

  const after = planted.page ? await driver.inPage(SNAPSHOT) : undefined;
  await surface(
    "visible page text",
    () => [before.title, before.text, before.html, after.title, after.text, after.html].join("\n"),
    { live: all, proof: planted.page },
  );
  await surface(
    "page URL and fixture requests",
    async () => [before.url, after.url, await driver.pageUrl(), JSON.stringify(driver.requests)].join("\n"),
    { live: ["url", "base64"], proof: planted.page && mine.length > 0 },
  );

  const stored = planted.storage ? await driver.readStorage() : undefined;
  for (const area of ["local", "session", "sync"])
    await surface("extension storage: " + area, () => JSON.stringify(stored[area]), {
      live: all,
      proof: planted.storage && typeof stored?.[area] === "object",
    });
  let removed = false;
  try {
    await driver.removeStorage(["ovLeakControl"]);
    removed = !JSON.stringify(await driver.readStorage()).includes("ovLeakControl");
  } catch {
    removed = false;
  }
  if (!removed) row("extension storage: control removed", "FAIL", "n/a", "");

  // The host log starts with the control lines each time the browser starts the host.
  await surface(
    "native host diagnostics",
    async () =>
      (await fs.readFile(paths.hostLog, "latin1")) +
      (await readTree(paths.home, (file) => file === path.join(paths.home, "Library"))).text,
    { live: all },
  );
  // A ready binding proves the broker answered; a fresh missing alias on the second
  // call must appear in both the JSON result and the real CLI diagnostic stream.
  const alias = "control_" + control.fragment + "_" + ordinal;
  await fs.writeFile(path.join(paths.cliScratch, ".env.oxidevault.unbound"), "PROBE={{" + alias + "}}\n");
  const ready = await runCli(paths.cli, paths.accessRoot, paths.cliScratch, []);
  const missing = await runCli(paths.cli, paths.accessRoot, paths.cliScratch, ["--env", "unbound"]);
  await surface(
    "terminal client diagnostics",
    async () => [ready.stdout, ready.stderr, missing.stdout, missing.stderr, (await readTree(paths.cliScratch)).text].join("\n"),
    { proof: verifyCli(ready, missing, alias) },
  );
  let events = [];
  try {
    events = await fillEvents(paths.accessRoot);
  } catch {
    events = [];
  }
  await surface("desktop access history", async () => (await readTree(paths.accessRoot)).text, {
    proof: events.length === ordinal && events.at(-1)?.outcome === EXPECTED[scenario].outcome,
  });
}
