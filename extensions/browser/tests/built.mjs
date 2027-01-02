// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-OVR] [DES-FORM]
// Helpers that load the built extension, never its TypeScript source. The background bundle
// runs in an isolated context against a scripted browser API, so a test sees the same code a
// browser would load.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

export const TARGETS = { chromium: "chrome-mv3", firefox: "firefox-mv3" };
export const CHROMIUM_ID = "bnalilkmbijhjcklmbgpdcbaldnjdfna";
export const GECKO_ID = "browser@oxidevault.dev";

const project = fileURLToPath(new URL("../", import.meta.url));

/** Select the packaged resources for bundle qualification, or the WXT build during development. */
export function outputDirectory(target) {
  const bundle = process.env.OXIDEVAULT_TEST_BUNDLE;
  if (bundle && !path.isAbsolute(bundle)) {
    throw new Error("OXIDEVAULT_TEST_BUNDLE must be an absolute .app path.");
  }
  const directory = bundle
    ? path.join(bundle, "Contents/Resources", target === "firefox" ? "browser-firefox" : "browser")
    : path.resolve(project, process.env.OXIDEVAULT_EXTENSION_OUT || ".output", TARGETS[target]);
  if (!fs.existsSync(path.join(directory, "manifest.json")))
    throw new Error(
      "No " + target + " build at " + directory + ". Run npm run build first.",
    );
  return directory;
}

export function readManifest(target) {
  return JSON.parse(
    fs.readFileSync(path.join(outputDirectory(target), "manifest.json"), "utf8"),
  );
}

function area(log, name) {
  const data = {};
  return {
    data,
    api: {
      async setAccessLevel(options) {
        log.push([name, "setAccessLevel", options.accessLevel]);
      },
      async get(key) {
        return key in data ? { [key]: data[key] } : {};
      },
      async set(items) {
        log.push([name, "set", Object.keys(items)]);
        Object.assign(data, items);
      },
      async remove(key) {
        log.push([name, "remove", key]);
        delete data[key];
      },
    },
  };
}

/**
 * Run the built background of one target. Returns controls for the scripted browser:
 * `send(op)` posts a popup message, `port()` is the latest native port, `injections` lists
 * each `scripting.executeScript` call and `inject` decides what each one returns.
 */
// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
export function loadBackground(target) {
  const directory = outputDirectory(target);
  const manifest = readManifest(target);
  const script =
    manifest.background.service_worker ?? manifest.background.scripts[0];
  const id = target === "firefox" ? GECKO_ID : CHROMIUM_ID;
  const base =
    target === "firefox"
      ? "moz-extension://00000000-0000-4000-8000-000000000000"
      : "chrome-extension://" + CHROMIUM_ID;
  const storageLog = [];
  const local = area(storageLog, "local");
  const session = area(storageLog, "session");
  const ports = [];
  const injections = [];
  const control = {
    storageLog,
    local: local.data,
    session: session.data,
    injections,
    tab: { id: 7, windowId: 3, url: "https://login.example.test/start" },
    inject: () => [],
    connectFails: false,
    port: () => ports.at(-1),
    popupUrl: base + "/popup.html",
    id,
  };
  let listener;
  const api = {
    runtime: {
      id,
      onConnect: { addListener: (fn) => (control.connect = fn) },
      onInstalled: { addListener: (fn) => (control.install = fn) },
      lastError: undefined,
      getManifest: () => ({ version: "0.1.0" }),
      getURL: (file) => base + (file.startsWith("/") ? file : "/" + file),
      connectNative(name) {
        if (control.connectFails) throw new Error("synthetic");
        const port = {
          name,
          sent: [],
          disconnected: false,
          onMessage: { addListener: (fn) => (port.message = fn) },
          onDisconnect: { addListener: (fn) => (port.drop = fn) },
          postMessage: (envelope) => port.sent.push(envelope),
          disconnect: () => (port.disconnected = true),
        };
        ports.push(port);
        return port;
      },
      onMessage: { addListener: (fn) => (listener = fn) },
    },
    storage: { local: local.api, session: session.api },
    tabs: {
      async create({ url }) { control.opened = url; },
      query: async () => [control.tab],
      onUpdated: { addListener: (fn) => (control.tabUpdated = fn) },
      onRemoved: { addListener: (fn) => (control.tabRemoved = fn) },
    },
    commands: { onCommand: { addListener: (fn) => (control.command = fn) } },
    action: { async setBadgeText({ text }) { control.badge = text; } },
    contextMenus: {
      create(options) { control.menu = options; },
      onClicked: { addListener: (fn) => (control.click = fn) },
    },
    scripting: {
      async executeScript(details) {
        injections.push(details);
        return control.inject(details, injections.length);
      },
    },
  };
  const context = vm.createContext({
    // One browser exposes `browser`; the other exposes `chrome` only.
    ...(target === "firefox" ? { browser: api } : {}),
    chrome: api,
    crypto: globalThis.crypto,
    URL,
    console,
    setTimeout,
    clearTimeout,
  });
  vm.runInContext(fs.readFileSync(path.join(directory, script), "utf8"), context, {
    filename: script,
  });
  if (!listener) throw new Error("The background registered no listener.");
  control.deliver = (message, sender) =>
    new Promise((resolve) => {
      if (listener(message, sender, resolve) !== true) resolve(undefined);
    });
  control.send = (op) =>
    control.deliver({ op, tab: control.tab }, { id, url: control.popupUrl });
  control.settle = async () => {
    for (let n = 0; n < 20; n++) await new Promise((r) => setImmediate(r));
  };
  /** Answer the outstanding native request and return it. */
  control.answer = async (body) => {
    await control.settle();
    const port = control.port();
    const request = port.sent.at(-1);
    port.message({ v: 4, id: request.id, ...body });
    await control.settle();
    return request;
  };
  return control;
}

/**
 * The page function exactly as the browser would serialise it: the source text of the
 * function the built background passes to `scripting.executeScript`.
 */
// @see docs/specs/430-browser-fill/spec.md [FR-3] [FR-4] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-FORM]
export async function pageFunctionSource(target) {
  const background = loadBackground(target);
  background[target === "firefox" ? "session" : "local"].pairBearer =
    "a".repeat(64);
  await background.send("fill");
  await background.settle();
  const [first] = background.injections;
  if (typeof first?.func !== "function")
    throw new Error("The background injected no function.");
  return Function.prototype.toString.call(first.func);
}
