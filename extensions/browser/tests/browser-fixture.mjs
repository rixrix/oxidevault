// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, X509Certificate } from "node:crypto";
import fs from "node:fs/promises";
import https from "node:https";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { CHROMIUM_ID, outputDirectory } from "./built.mjs";

/** Write the scripted native helper into `temporary` and return its path. */
export async function writeFixtureHost(temporary) {
  const host = path.join(temporary, "fixture-host");
  const hostTemplate = await fs.readFile(
    new URL("./fixture-host.cjs", import.meta.url),
    "utf8",
  );
  await fs.writeFile(host, "#!" + process.execPath + "\n" + hostTemplate, {
    mode: 0o700,
  });
  return host;
}

const LOGIN_FORM =
  '<!doctype html><form action="/session"><input autocomplete="username"><input type="password" autocomplete="current-password"></form>';

/**
 * Serve one login form over loopback HTTPS with a one-day certificate made for this run.
 * `count` starts that many listeners, each its own origin, sharing the certificate. Every
 * request is appended to `requests` in memory with its method, address and body.
 */
export async function startFixtureSite(
  temporary,
  { html = LOGIN_FORM, count = 1 } = {},
) {
  const key = path.join(temporary, "tls-key.pem"),
    cert = path.join(temporary, "tls-cert.pem");
  execFileSync(
    "openssl",
    [
      "req",
      "-x509",
      "-newkey",
      "rsa:2048",
      "-keyout",
      key,
      "-out",
      cert,
      "-days",
      "1",
      "-nodes",
      "-subj",
      "/CN=127.0.0.1",
    ],
    { stdio: "ignore" },
  );
  const publicCert = await fs.readFile(cert);
  const spki = createHash("sha256")
    .update(
      new X509Certificate(publicCert).publicKey.export({
        type: "spki",
        format: "der",
      }),
    )
    .digest("base64");
  const requests = [];
  const options = { key: await fs.readFile(key), cert: publicCert };
  const servers = [];
  for (let n = 0; n < count; n++) {
    const server = https.createServer(options, (req, res) => {
      const entry = {
        method: req.method,
        host: req.headers.host,
        url: req.url,
        referer: req.headers.referer ?? "",
        body: "",
      };
      requests.push(entry);
      req.setEncoding("latin1");
      req.on("data", (chunk) => {
        if (entry.body.length < 65536) entry.body += chunk;
      });
      res.setHeader("content-type", "text/html; charset=utf-8");
      res.end(html);
    });
    await new Promise((resolve, reject) =>
      // OXIDEVAULT_SITE_PORT pins the first fixture site, so a prepared vault entry stays valid.
      server.once("error", reject).listen(sitePort(), "127.0.0.1", resolve),
    );
    servers.push(server);
  }
  return { server: servers[0], servers, spki, requests };
}

let sitesStarted = 0;
function sitePort() {
  return sitesStarted++ === 0 ? Number(process.env.OXIDEVAULT_SITE_PORT) || 0 : 0;
}

export async function withBrowser({ nativeHost, accessRoot, site }, test) {
  if (process.platform === "win32")
    throw new Error("Windows requires an isolated registry harness.");
  const { chromium } = createRequire(import.meta.url)(
    process.env.PLAYWRIGHT_MODULE || "playwright",
  );
  // Load the built Chromium output, the same files a user loads unpacked.
  const source = outputDirectory("chromium");
  const temporary = await fs.mkdtemp(
    path.join(
      accessRoot ? path.dirname(accessRoot) : tmpdir(),
      "oxidevault-browser-test-",
    ),
  );
  const profile = path.join(temporary, "profile");
  const extension = path.join(temporary, "extension");
  const extensionId = CHROMIUM_ID;
  let context, server, servers, requests;

  async function until(check) {
    // OXIDEVAULT_WAIT_MS lengthens the wait when a person answers the desktop by hand.
    const deadline = Date.now() + (Number(process.env.OXIDEVAULT_WAIT_MS) || 8000);
    while (Date.now() < deadline) {
      if (await check()) return;
      await delay(30);
    }
    throw new Error("Timed out waiting for synthetic browser state.");
  }

  try {
    await fs.cp(source, extension, { recursive: true });
    const hostDirectory = path.join(profile, "NativeMessagingHosts");
    await fs.mkdir(hostDirectory, { recursive: true });
    const host = nativeHost || (await writeFixtureHost(temporary));
    const registration = path.join(
      hostDirectory,
      "dev.oxidevault.browser.json",
    );
    await fs.writeFile(
      registration,
      JSON.stringify({
        name: "dev.oxidevault.browser",
        description: "Synthetic browser helper",
        type: "stdio",
        path: host,
        allowed_origins: ["chrome-extension://" + extensionId + "/"],
      }),
    );
    let spki;
    ({ server, servers, spki, requests } = await startFixtureSite(
      temporary,
      site,
    ));
    const isolatedHome = path.join(temporary, "home");
    await fs.mkdir(isolatedHome);
    context = await chromium.launchPersistentContext(profile, {
      // Set CHROMIUM_HEADED to watch the run; CHROMIUM_SLOW_MS adds a pause per action.
      headless: !process.env.CHROMIUM_HEADED,
      slowMo: Number(process.env.CHROMIUM_SLOW_MS) || 0,
      chromiumSandbox: true,
      channel: "chromium",
      executablePath: process.env.CHROMIUM_EXECUTABLE,
      env: {
        PATH: process.env.PATH,
        HOME: isolatedHome,
        CFFIXED_USER_HOME: isolatedHome,
        TMPDIR: temporary,
        ...(accessRoot ? { OXIDEVAULT_ACCESS_DIR: accessRoot } : {}),
      },
      ignoreDefaultArgs: ["--disable-extensions"],
      args: [
        "--enable-unsafe-extension-debugging",
        "--ignore-certificate-errors-spki-list=" + spki,
      ],
    });
    const loader = await context.browser().newBrowserCDPSession();
    try {
      const loaded = await loader.send("Extensions.loadUnpacked", {
        path: extension,
      });
      assert.equal(loaded.id, extensionId);
    } finally {
      await loader.detach();
    }
    const worker =
      context.serviceWorkers()[0] ||
      (await context.waitForEvent("serviceworker"));
    assert.equal(new URL(worker.url()).host, extensionId);
    const ui = await context.newPage();
    await ui.goto("chrome-extension://" + extensionId + "/popup.html");
    const command = (op) =>
      ui.evaluate(async (op) => {
        const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
        return chrome.runtime.sendMessage({ op, tab: { id: tab?.id, url: tab?.url } });
      }, op);
    const waitState = (phase) =>
      until(async () => (await command("state")).phase === phase);
    const page = await context.newPage();
    const url = "https://127.0.0.1:" + server.address().port;
    await page.goto(url);
    async function triggerAction() {
      const browserCDP = await context.browser().newBrowserCDPSession();
      try {
        const { targetInfos } = await browserCDP.send("Target.getTargets", {
          filter: [{ type: "tab" }],
        });
        const tab = targetInfos.find(
          (t) => t.type === "tab" && t.url === page.url(),
        );
        if (!tab)
          throw new Error(
            "Cannot locate the browser tab target for the HTTPS fixture.",
          );
        await browserCDP.send("Extensions.triggerAction", {
          id: extensionId,
          targetId: tab.targetId,
        });
      } finally {
        await browserCDP.detach();
      }
    }
    await test({
      context,
      worker,
      ui,
      page,
      url,
      urls: servers.map((s) => "https://127.0.0.1:" + s.address().port),
      requests,
      home: isolatedHome,
      temporary,
      registration,
      command,
      waitState,
      until,
      triggerAction,
    });
  } finally {
    try {
      await context?.close();
    } finally {
      for (const s of servers ?? [])
        await new Promise((resolve) => s.close(resolve));
      await fs.rm(temporary, { recursive: true, force: true });
    }
  }
}
