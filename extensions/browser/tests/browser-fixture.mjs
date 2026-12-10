import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, X509Certificate } from "node:crypto";
import fs from "node:fs/promises";
import https from "node:https";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";

export async function withBrowser({ nativeHost, accessRoot }, test) {
  if (process.platform === "win32")
    throw new Error("Windows requires an isolated registry harness.");
  const { chromium } = createRequire(import.meta.url)(
    process.env.PLAYWRIGHT_MODULE || "playwright",
  );
  const source = fileURLToPath(new URL("../", import.meta.url));
  const temporary = await fs.mkdtemp(
    path.join(
      accessRoot ? path.dirname(accessRoot) : tmpdir(),
      "oxidevault-browser-test-",
    ),
  );
  const profile = path.join(temporary, "profile");
  const extension = path.join(temporary, "extension");
  const extensionId = "bnalilkmbijhjcklmbgpdcbaldnjdfna";
  let context, server;

  async function until(check) {
    const deadline = Date.now() + 8000;
    while (Date.now() < deadline) {
      if (await check()) return;
      await delay(30);
    }
    throw new Error("Timed out waiting for synthetic browser state.");
  }

  try {
    await fs.mkdir(extension);
    for (const f of await fs.readdir(source, { withFileTypes: true })) {
      if (f.isFile() && /\.(html|mjs|css|json)$/.test(f.name))
        await fs.copyFile(
          path.join(source, f.name),
          path.join(extension, f.name),
        );
    }
    const hostDirectory = path.join(profile, "NativeMessagingHosts");
    await fs.mkdir(hostDirectory, { recursive: true });
    const host = nativeHost || path.join(temporary, "fixture-host");
    if (!nativeHost) {
      const hostTemplate = await fs.readFile(
        new URL("./fixture-host.cjs", import.meta.url),
        "utf8",
      );
      await fs.writeFile(host, "#!" + process.execPath + "\n" + hostTemplate, {
        mode: 0o700,
      });
    }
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
    const html =
      '<!doctype html><form action="/session"><input autocomplete="username"><input type="password" autocomplete="current-password"></form>';
    server = https.createServer(
      { key: await fs.readFile(key), cert: publicCert },
      (req, res) => res.end(html),
    );
    await new Promise((resolve, reject) =>
      server.once("error", reject).listen(0, "127.0.0.1", resolve),
    );
    const isolatedHome = path.join(temporary, "home");
    await fs.mkdir(isolatedHome);
    context = await chromium.launchPersistentContext(profile, {
      headless: true,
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
      ui.evaluate((op) => chrome.runtime.sendMessage({ op }), op);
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
      if (server) await new Promise((resolve) => server.close(resolve));
      await fs.rm(temporary, { recursive: true, force: true });
    }
  }
}
