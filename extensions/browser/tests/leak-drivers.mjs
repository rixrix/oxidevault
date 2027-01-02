// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// Browser adapters for the leak matrix. Each gives leak.mjs the same small set of actions
// and captures, so the scenarios, the scanner and the controls are one piece of code.
//
// Firefox uses its add-on debugger for console events outside ordinary tabs.
import { withBrowser } from "./browser-fixture.mjs";
import { GECKO_ID } from "./built.mjs";
import { withFirefox } from "./firefox-fixture.mjs";
import { FIXTURE_HTML } from "./leak.mjs";

const site = { html: FIXTURE_HTML, count: 3 };

// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
export async function withChromiumDriver({ nativeHost, accessRoot }, test) {
  await withBrowser(
    { nativeHost, accessRoot, site },
    async ({ context, ui, page, urls, requests, home, command, waitState, triggerAction }) => {
      const consoles = { page: [], extension: [], popup: [], background: [] };
      const keep = (list, message) =>
        list.push(message.type() + " " + message.text() + " " + (message.location()?.url ?? ""));
      // Pages of the context: the fixture tab is the page console, every other page is an
      // extension document.
      context.on("console", (message) => {
        if (message.page() === page) {
          keep(consoles.page, message);
          return;
        }
        keep(consoles.extension, message);
        if (message.page() === ui) keep(consoles.popup, message);
      });
      context.on("weberror", (error) =>
        (error.page() === page ? consoles.page : consoles.extension).push(
          "error " + String(error.error()?.stack ?? error.error()),
        ),
      );
      // The background is a service worker. A stopped worker is replaced by a new one.
      const watch = (worker) => worker.on("console", (message) => {
        keep(consoles.background, message);
        keep(consoles.extension, message);
      });
      context.serviceWorkers().forEach(watch);
      context.on("serviceworker", watch);
      await test({
        name: "Chromium " + context.browser().version(),
        origins: urls,
        requests,
        home,
        triggerAction,
        command,
        waitState,
        goto: (url) => page.goto(url),
        pageUrl: () => page.url(),
        inPage: (body, arg) =>
          page.evaluate(([body, arg]) => new Function("arg", body)(arg), [body, arg ?? null]),
        logInPage: (lines) => page.evaluate((lines) => lines.forEach((line) => console.log(line)), lines),
        logInPopup: (lines) => ui.evaluate((lines) => lines.forEach((line) => console.log(line)), lines),
        async logInBackground(lines) {
          const worker = context.serviceWorkers().at(-1);
          if (!worker) throw new Error("no background");
          await worker.evaluate((lines) => lines.forEach((line) => console.log(line)), lines);
        },
        pageConsole: () => consoles.page.join("\n"),
        extensionConsole: (source) => consoles[source ?? "extension"].join("\n"),
        readStorage: () =>
          ui.evaluate(async () => ({
            local: await chrome.storage.local.get(),
            session: await chrome.storage.session.get(),
            sync: await chrome.storage.sync.get(),
          })),
        writeStorage: (items) =>
          ui.evaluate(
            (items) =>
              Promise.all(
                [chrome.storage.local, chrome.storage.session, chrome.storage.sync].map((area) =>
                  area.set(items),
                ),
              ).then(() => true),
            items,
          ),
        removeStorage: (keys) =>
          ui.evaluate(
            (keys) =>
              Promise.all(
                [chrome.storage.local, chrome.storage.session, chrome.storage.sync].map((area) =>
                  area.remove(keys),
                ),
              ).then(() => true),
            keys,
          ),
      });
    },
  );
}

// Evaluated by BiDi in the disposable browser's privileged window. The local debugger
// watches only this add-on. Firefox does not send its extension console messages over
// BiDi's log.entryAdded. Keep a copy as resources arrive, including from closed popups.
async function watchAddonConsole(id) {
  const { require } = ChromeUtils.importESModule("resource://devtools/shared/loader/Loader.sys.mjs");
  const { CommandsFactory } = require("resource://devtools/shared/commands/commands-factory.js");
  const commands = await CommandsFactory.forAddon(id);
  await commands.targetCommand.startListening();
  const resources = commands.resourceCommand;
  const records = [];
  async function textOf(value) {
    if (typeof value?.string === "function") return value.string();
    return value?.getGrip?.() ?? value;
  }
  async function record(resource) {
    const error = resource.pageError;
    const windowId = resource.innerWindowID ?? error?.innerWindowID;
    const document = windowId && WindowGlobalParent.getByInnerWindowId(windowId)?.documentURI?.filePath;
    const source = document === "/popup.html" ? "popup"
      : document === "/_generated_background_page.html" ? "background" : "other";
    const args = await Promise.all((resource.arguments ?? []).map(textOf));
    const text = JSON.stringify([resource.level, resource.filename, args,
      resource.stacktrace, error?.sourceName, await textOf(error?.errorMessage),
      await textOf(error?.exception), error?.stacktrace, error?.notes]);
    return { source, text };
  }
  await resources.watchResources([resources.TYPES.CONSOLE_MESSAGE, resources.TYPES.ERROR_MESSAGE], {
    onAvailable(batch) {
      for (const resource of batch) records.push(record(resource).catch(() => null));
    },
  });
  window.readFixtureAddonConsole = async (source) => {
    const captured = await Promise.all(records);
    if (captured.includes(null)) throw new Error("Firefox add-on console capture failed.");
    return JSON.stringify(captured.filter((item) => !source || item.source === source)
      .map((item) => item.text).join("\n"));
  };
  return JSON.stringify(true);
}

// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
export async function withFirefoxDriver(firefox, { nativeHost, accessRoot, parent }, test) {
  await withFirefox(
    firefox,
    { nativeHost, accessRoot, site, parent },
    async ({ version, call, evaluate, callWith, onEvent, chrome, ui, page, urls, requests, home, open, command, waitState, triggerAction }) => {
      const consoles = { page: [], extension: [] };
      onEvent((method, params) => {
        if (method !== "log.entryAdded") return;
        const line = [params.level, params.text, ...(params.args ?? []).map((a) => String(a.value ?? ""))].join(" ");
        (params.source?.context === page ? consoles.page : consoles.extension).push(line);
      });
      await call("session.subscribe", { events: ["log.entryAdded"] });
      const inExtension = (body, arg) =>
        callWith(ui, "async (text) => { const arg = JSON.parse(text); " + body + " }", arg);
      await evaluate(chrome, `(${watchAddonConsole})(${JSON.stringify(GECKO_ID)})`);
      await test({
        name: "Firefox " + version,
        origins: urls,
        requests,
        home,
        triggerAction,
        command,
        waitState,
        goto: (url) => open(url),
        pageUrl: async () =>
          (await call("browsingContext.getTree", { root: page })).contexts[0].url,
        inPage: (body, arg) =>
          callWith(
            page,
            "(text) => JSON.stringify(new Function('arg', " + JSON.stringify(body) + ")(JSON.parse(text)))",
            arg,
          ),
        logInPage: (lines) =>
          callWith(page, "(text) => { JSON.parse(text).forEach((line) => console.log(line)); return 'true'; }", lines),
        logInPopup: (lines) =>
          inExtension("arg.forEach((line) => window.console.log(line)); return 'true';", lines),
        logInBackground: (lines) =>
          inExtension(
            "const background = await browser.runtime.getBackgroundPage();" +
              "arg.forEach((line) => background.console.log(line)); return 'true';",
            lines,
          ),
        pageConsole: () => consoles.page.join("\n"),
        async extensionConsole(source) {
          const addon = await evaluate(chrome, `window.readFixtureAddonConsole(${JSON.stringify(source ?? null)})`);
          return source ? addon : consoles.extension.join("\n") + "\n" + addon;
        },
        readStorage: () =>
          inExtension(
            "return JSON.stringify({ local: await browser.storage.local.get(), session: await browser.storage.session.get(), sync: await browser.storage.sync.get() });",
          ),
        writeStorage: (items) =>
          inExtension(
            "await Promise.all([browser.storage.local, browser.storage.session, browser.storage.sync].map((area) => area.set(arg))); return 'true';",
            items,
          ),
        removeStorage: (keys) =>
          inExtension(
            "await Promise.all([browser.storage.local, browser.storage.session, browser.storage.sync].map((area) => area.remove(arg))); return 'true';",
            keys,
          ),
      });
    },
  );
}
