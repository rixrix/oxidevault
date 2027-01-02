// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// Launch a real Firefox 153 or later with the built Firefox output as a temporary add-on and
// drive it over the browser's own remote protocol, so it needs no extra package.
//
// Set FIREFOX_EXECUTABLE to choose a binary. Set FIREFOX_HEADED=1 to watch the run.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { startFixtureSite, writeFixtureHost } from "./browser-fixture.mjs";
import { GECKO_ID, outputDirectory } from "./built.mjs";

/** Exit status of a harness that could not run because no usable Firefox was found. */
export const NOT_RUN = 77;
export const MINIMUM = 153;

export function findFirefox() {
  const applications = ["/Applications", path.join(homedir(), "Applications")];
  const editions = ["Firefox", "Firefox Developer Edition", "Firefox Nightly"];
  const candidates = process.env.FIREFOX_EXECUTABLE ? [process.env.FIREFOX_EXECUTABLE] : [
    ...applications.flatMap((root) =>
      editions.map((name) => path.join(root, name + ".app", "Contents", "MacOS", "firefox")),
    ),
    "/usr/bin/firefox",
  ];
  const found = [];
  for (const executable of candidates) {
    try {
      // A launcher script whose application is missing fails here and is skipped.
      const text = execFileSync(executable, ["--version"], {
        encoding: "utf8",
        stdio: ["ignore", "pipe", "ignore"],
        timeout: 20_000,
      });
      const major = Number(/\bFirefox (\d+)\./i.exec(text)?.[1]);
      if (major >= MINIMUM) return { executable, version: text.trim() };
      found.push(text.trim());
    } catch {
      // Try the next candidate.
    }
  }
  return { found };
}

/** The line a harness prints before it exits with `NOT_RUN`. */
export function notRunMessage(firefox, what = "") {
  return (
    "NOT RUN" +
    what +
    ": no Firefox found" +
    (firefox.found.length
      ? " at version " + MINIMUM + " or later (saw " + firefox.found.join(", ") + ")"
      : "") +
    ". Set FIREFOX_EXECUTABLE to a Firefox " + MINIMUM + " or later binary."
  );
}

/** A BiDi command must end even when the browser crashes or stops replying. */
export function firefoxCommands(socket, timeout = 15_000) {
  const waiting = new Map();
  const listeners = [];
  let serial = 0;
  let closed = false;
  function disconnect() {
    closed = true;
    for (const { timer, reject } of waiting.values()) {
      clearTimeout(timer);
      reject(new Error("Firefox closed its remote connection."));
    }
    waiting.clear();
  }
  socket.addEventListener("close", disconnect);
  socket.addEventListener("error", disconnect);
  socket.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    if (message.type === "event") {
      for (const listener of listeners) listener(message.method, message.params);
      return;
    }
    const request = waiting.get(message.id);
    if (!request) return;
    waiting.delete(message.id);
    clearTimeout(request.timer);
    if (message.type === "success") request.resolve(message.result);
    else request.reject(new Error(message.error + ": " + message.message));
  });
  return {
    onEvent: (listener) => listeners.push(listener),
    call: (method, params = {}) => new Promise((resolve, reject) => {
      if (closed) return reject(new Error("Firefox closed its remote connection."));
      const id = ++serial;
      const timer = setTimeout(() => {
        waiting.delete(id);
        reject(new Error("Firefox timed out during " + method + "."));
      }, timeout);
      waiting.set(id, { resolve, reject, timer });
      try {
        socket.send(JSON.stringify({ id, method, params }));
      } catch (error) {
        waiting.delete(id);
        clearTimeout(timer);
        reject(error);
      }
    }),
  };
}

/**
 * Run `test` against one Firefox with a temporary home and profile. `nativeHost` replaces the
 * scripted helper, `accessRoot` names the desktop profile the host connects to and `site`
 * is passed to the fixture site. `parent` is where the temporary folder is made.
 */
export async function withFirefox(
  firefox,
  { nativeHost, accessRoot, site, parent = tmpdir() },
  test,
) {
  const extension = outputDirectory("firefox");
  const temporary = await fs.mkdtemp(path.join(parent, "oxidevault-firefox-test-"));
  let child, socket, servers;

  async function until(check, what) {
    const deadline = Date.now() + 15_000;
    while (Date.now() < deadline) {
      if (await check()) return;
      await delay(50);
    }
    throw new Error("Timed out waiting for " + what + ".");
  }

  try {
    // Firefox reads native host manifests from the user's home, not the profile. Give the
    // browser a temporary home so the run never touches the real folder.
    const home = path.join(temporary, "home");
    const profile = path.join(temporary, "profile");
    const hosts = path.join(home, process.platform === "darwin"
      ? "Library/Application Support/Mozilla/NativeMessagingHosts"
      : ".mozilla/native-messaging-hosts");
    await fs.mkdir(hosts, { recursive: true });
    // macOS can put a deny-delete ACL on a Downloads folder it creates for Firefox.
    await fs.mkdir(path.join(home, "Downloads"));
    await fs.mkdir(profile);
    await fs.writeFile(
      path.join(profile, "user.js"),
      [
        'user_pref("browser.shell.checkDefaultBrowser", false);',
        'user_pref("datareporting.policy.dataSubmissionEnabled", false);',
        'user_pref("toolkit.telemetry.enabled", false);',
        'user_pref("app.update.enabled", false);',
        'user_pref("browser.startup.homepage_override.mstone", "ignore");',
        'user_pref("browser.aboutwelcome.enabled", false);',
        "",
      ].join("\n"),
    );
    const registration = path.join(hosts, "dev.oxidevault.browser.json");
    await fs.writeFile(
      registration,
      JSON.stringify({
        name: "dev.oxidevault.browser",
        description: "Synthetic browser helper",
        type: "stdio",
        path: nativeHost || (await writeFixtureHost(temporary)),
        allowed_extensions: [GECKO_ID],
      }),
    );
    let requests;
    ({ servers, requests } = await startFixtureSite(temporary, site));
    const urls = servers.map((s) => "https://127.0.0.1:" + s.address().port);
    const url = urls[0] + "/";

    child = spawn(
      firefox.executable,
      [
        "--profile",
        profile,
        "--no-remote",
        "--remote-debugging-port",
        "0",
        "--remote-allow-system-access",
        ...(process.env.FIREFOX_HEADED ? [] : ["--headless"]),
      ],
      {
        env: {
          PATH: process.env.PATH,
          HOME: home,
          CFFIXED_USER_HOME: home,
          // Newer Firefox requires this explicit opt-in to drive its toolbar through BiDi.
          MOZ_REMOTE_ALLOW_SYSTEM_ACCESS: "1",
          TMPDIR: temporary,
          ...(accessRoot ? { OXIDEVAULT_ACCESS_DIR: accessRoot } : {}),
        },
        stdio: ["ignore", "ignore", "pipe"],
      },
    );
    let log = "";
    let spawnError;
    child.once("error", (error) => { spawnError = error; });
    const startup = (chunk) => {
      if (log.length < 1 << 20) log += chunk;
    };
    child.stderr.on("data", startup);
    let endpoint;
    await until(() => {
      endpoint = /WebDriver BiDi listening on (ws:\/\/\S+)/.exec(log)?.[1];
      if (spawnError) throw spawnError;
      return Boolean(endpoint) || child.exitCode !== null || child.signalCode !== null;
    }, "the browser's remote protocol");
    child.stderr.off("data", startup);
    child.stderr.resume();
    if (!endpoint) throw new Error("Firefox exited before its remote protocol started.");

    socket = new WebSocket(endpoint + "/session");
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("Firefox remote connection timed out.")), 15_000);
      const refused = () => {
        clearTimeout(timer);
        reject(new Error("Firefox refused the remote connection."));
      };
      socket.addEventListener("open", () => {
        clearTimeout(timer);
        socket.removeEventListener("error", refused);
        socket.removeEventListener("close", refused);
        resolve();
      }, { once: true });
      socket.addEventListener("error", refused, { once: true });
      socket.addEventListener("close", refused, { once: true });
    });
    const { call, onEvent } = firefoxCommands(socket);
    const unwrap = (reply) => {
      if (reply.type !== "success")
        throw new Error("Script failed: " + (reply.exceptionDetails?.text ?? "unknown"));
      return reply.result.type === "string" ? JSON.parse(reply.result.value) : undefined;
    };
    // Evaluate an expression that yields a JSON string, in one browsing context.
    async function evaluate(context, expression) {
      return unwrap(
        await call("script.evaluate", {
          expression,
          target: { context },
          awaitPromise: true,
        }),
      );
    }
    // Call a function that takes one JSON string and yields a JSON string. The argument
    // travels beside the source text, so it never appears in a script error.
    async function callWith(context, declaration, argument) {
      return unwrap(
        await call("script.callFunction", {
          functionDeclaration: declaration,
          arguments: [{ type: "string", value: JSON.stringify(argument ?? null) }],
          target: { context },
          awaitPromise: true,
        }),
      );
    }

    const session = await call("session.new", {
      capabilities: { alwaysMatch: { acceptInsecureCerts: true } },
    });
    const installed = await call("webExtension.install", {
      extensionData: { type: "path", path: extension },
    });
    assert.equal(installed.extension, GECKO_ID);

    // The privileged window gives this run two things a page cannot do: read the add-on's
    // per-profile address, and click its real toolbar button, which grants activeTab.
    const chrome = (await call("browsingContext.getTree", { "moz:scope": "chrome" }))
      .contexts[0].context;
    const hostname = await evaluate(
      chrome,
      "JSON.stringify(WebExtensionPolicy.getByID(" +
        JSON.stringify(GECKO_ID) +
        ").mozExtensionHostname)",
    );
    const widget =
      GECKO_ID.toLowerCase().replace(/[^a-z0-9_-]/g, "_") + "-browser-action";
    const triggerAction = async () => {
      assert.equal(
        await evaluate(
          chrome,
          "(async () => {" +
            "await window.gUnifiedExtensions.openPanel(null, 'extension_browser_action_popup');" +
            "const node = document.getElementById(" + JSON.stringify(widget) + ")?.querySelector('.unified-extensions-item-action-button');" +
            "if (!node) return JSON.stringify(false);" +
            "node.click();" +
            // Close the panel after the browser has granted access to the active tab.
            "await new Promise((r) => setTimeout(r, 300));" +
            "node.closest('panel')?.hidePopup?.();" +
            "document.querySelectorAll('panel[viewId], .webextension-popup-browser').forEach((p) => p.closest('panel')?.hidePopup?.());" +
            "return JSON.stringify(true); })()",
        ),
        true,
        "the toolbar button exists",
      );
    };

    const ui = (await call("browsingContext.create", { type: "tab" })).context;
    await call("browsingContext.navigate", {
      context: ui,
      url: "moz-extension://" + hostname + "/popup.html",
      wait: "complete",
    });
    let page = (await call("browsingContext.create", { type: "tab" })).context;
    const open = async (address = url) => {
      await call("browsingContext.navigate", { context: page, url: address, wait: "complete" });
      await call("browsingContext.activate", { context: page });
    };
    /** Open the login page in a new tab, after the earlier one was closed. */
    const reopen = async () => {
      page = (await call("browsingContext.create", { type: "tab" })).context;
      await open();
    };
    const command = (op) =>
      evaluate(
        ui,
        "browser.tabs.query({active:true,lastFocusedWindow:true}).then(([tab]) => " +
        "browser.runtime.sendMessage({ op: " + JSON.stringify(op) +
        ", tab: {id:tab?.id,url:tab?.url} })).then(JSON.stringify)",
      );
    const waitState = (phase) =>
      until(async () => (await command("state")).phase === phase, "phase " + phase);
    const inPage = (body) => evaluate(page, "JSON.stringify((() => {" + body + "})())");

    await test({
      version: session.capabilities?.browserVersion ?? firefox.version,
      call,
      evaluate,
      callWith,
      onEvent,
      chrome,
      ui,
      get page() {
        return page;
      },
      reopen,
      url,
      urls,
      requests,
      home,
      temporary,
      registration,
      open,
      command,
      waitState,
      inPage,
      until,
      triggerAction,
    });
  } finally {
    try {
      socket?.close();
    } catch {
      // The browser may already be gone.
    }
    if (child?.pid && child.exitCode === null && child.signalCode === null) {
      await new Promise((resolve) => {
        const force = setTimeout(() => child.kill("SIGKILL"), 2_000);
        child.once("exit", () => { clearTimeout(force); resolve(); });
        child.kill();
      });
    }
    for (const server of servers ?? []) {
      await new Promise((resolve) => { server.close(resolve); server.closeAllConnections(); });
    }
    await fs.rm(temporary, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  }
}
