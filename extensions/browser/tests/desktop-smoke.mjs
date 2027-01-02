// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// Spawned by the GPUI integration test. stdout and stdin are an in-memory coordination pipe.
// Neither the vault login nor the pairing credential is transmitted through that pipe.
import assert from "node:assert/strict";
import { createInterface } from "node:readline";
import { withBrowser } from "./browser-fixture.mjs";

const commands = createInterface({ input: process.stdin, terminal: false })[
  Symbol.asyncIterator
]();
async function wait(command) {
  const next = await commands.next();
  assert.equal(next.value, command);
}
const [nativeHost, accessRoot] = process.argv.slice(2);
assert.ok(nativeHost && accessRoot);
await withBrowser(
  { nativeHost, accessRoot },
  async ({
    context,
    ui,
    page,
    url,
    command,
    waitState,
    until,
    triggerAction,
  }) => {
    process.stdout.write("origin " + url + "\n");
    await wait("enroll");
    // The browser-level command runs the toolbar action on the real HTTPS tab. Chrome grants
    // activeTab. Clicking controls in a separate extension-owned popup document lets the test
    // continue while GPUI owns focus; it does not grant additional access to the webpage.
    await triggerAction();
    // Pair and confirm go through the popup's own buttons. The popup reads the active tab once,
    // when it opens, and here it is a tab of its own, so it never offers Fill. The fill request
    // is sent as the popup would send it, as the leak drivers do; the popup's Fill button is
    // exercised on a real page in browser-smoke.mjs.
    const click = async (id) => {
      if (id === "fill") {
        void command("fill").catch(() => {});
        return;
      }
      await ui.locator('button[data-op="' + id + '"]').evaluate((button) => button.click());
    };
    await click("pair");
    await waitState("compare");
    process.stdout.write("code " + (await command("state")).code + "\n");
    await wait("confirm");
    await click("confirm");
    await waitState("paired");
    await page.evaluate(() => {
      window.submits = 0;
      document.addEventListener("submit", (e) => {
        e.preventDefault();
        window.submits++;
      });
    });
    await click("fill");
    await waitState("desktop_approval");
    process.stdout.write("requested login\n");
    await waitState("filled");
    assert.equal(
      await page.evaluate(
        () =>
          document.querySelector("input[type=password]").value ===
            "synthetic-password" &&
          document.querySelector("input[autocomplete=username]").value ===
            "synthetic-user" &&
          window.submits === 0,
      ),
      true,
    );
    async function verifyStorage() {
      assert.equal(
        await ui.evaluate(async () => {
          const [local, session, sync] = await Promise.all(
            [
              chrome.storage.local,
              chrome.storage.session,
              chrome.storage.sync,
            ].map((area) => area.get()),
          );
          const bytes = JSON.stringify([local, session, sync]);
          return (
            !bytes.includes("synthetic-user") &&
            !bytes.includes("synthetic-password") &&
            Object.keys(local).length === 1 &&
            /^[a-f0-9]{64}$/.test(local.pairBearer) &&
            Object.keys(session).length === 0 &&
            Object.keys(sync).length === 0
          );
        }),
        true,
        "extension storage contains only the protected browser pairing",
      );
    }
    await verifyStorage();
    process.stdout.write("filled\n");
    await wait("login steps");
    for (const shape of ["username", "password", "formless"]) {
      await page.goto(url);
      await page.evaluate((shape) => {
        const form = document.forms[0];
        if (shape === "formless") form.replaceWith(...form.childNodes);
        else form.querySelector(shape === "username" ? "[type=password]" : "[autocomplete=username]").remove();
      }, shape);
      await triggerAction();
      await command("fill");
      // Navigation and toolbar activation can take longer than a desktop draw.
      // Start the card check only when this step has reached the approval phase.
      await waitState("desktop_approval");
      process.stdout.write("requested " + shape + "\n");
      await waitState("filled");
      assert.equal(await page.evaluate((shape) => {
        const user = document.querySelector("[autocomplete=username]");
        const password = document.querySelector("[type=password]");
        return (shape === "password" ? !user : user?.value === "synthetic-user") &&
          (shape === "username" ? !password : password?.value === "synthetic-password");
      }, shape), true, shape);
      await verifyStorage();
      process.stdout.write(shape + "\n");
      await wait("next step");
    }
    await wait("second fill");
    // A stopped MV3 worker has no process-local state. Let a real extension message wake a new
    // worker. Chrome can reuse the target ID, so verify its in-memory filled state resets to idle
    // while the persistent pairing remains valid for the next operation.
    const inspector = await context.browser().newBrowserCDPSession();
    try {
      const findWorker = async () =>
        (await inspector.send("Target.getTargets")).targetInfos.find(
          (t) =>
            t.type === "service_worker" &&
            t.url === new URL("background.js", ui.url()).href,
        );
      assert.equal((await command("state")).phase, "filled");
      const old = await findWorker();
      assert.ok(old);
      assert.equal(
        (await inspector.send("Target.closeTarget", { targetId: old.targetId }))
          .success,
        true,
      );
      await until(async () => {
        try {
          const state = await command("state");
          return state.paired && state.phase === "idle";
        } catch {
          return false;
        }
      });
    } finally {
      await inspector.detach();
    }
    await page.reload();
    await triggerAction();
    await click("fill");
    await waitState("desktop_approval");
    process.stdout.write("cold worker requested fill\n");
    await wait("replace document");
    await page.reload();
    process.stdout.write("replaced\n");
    await waitState("document_changed");
    assert.equal(
      await page.evaluate(() =>
        [...document.querySelectorAll("input")].every(
          (input) => input.value === "",
        ),
      ),
      true,
    );
    await verifyStorage();
    process.stdout.write("cancelled\n");
    await wait("drop receipt");
    await triggerAction();
    // Inject a lost acknowledgement through a disposable extension-owned test client. It uses
    // the production native transport to confirm the login reached its recipient, then closes
    // that port before sending fill_ack. The broker cannot infer receipt from a completed write.
    process.stdout.write("dropping receipt\n");
    const receiptLost = await ui.evaluate(async () => {
      // The built extension exposes no module to import, so this client speaks the native
      // envelope directly on its own port.
      const port = chrome.runtime.connectNative("dev.oxidevault.browser");
      let waiting;
      port.onMessage.addListener((reply) => waiting?.(reply));
      port.onDisconnect.addListener(() => {
        void chrome.runtime.lastError;
        waiting?.(null);
      });
      const request = (op, fields) =>
        new Promise((resolve, reject) => {
          const id = crypto.randomUUID();
          waiting = (reply) =>
            reply?.v === 4 && reply.id === id && reply.ok === true
              ? resolve(reply.result)
              : reject(new Error("refused"));
          port.postMessage({ ...fields, v: 4, id, op });
        });
      const { pairBearer } = await chrome.storage.local.get("pairBearer");
      const [tab] = await chrome.tabs.query({
        active: true,
        lastFocusedWindow: true,
      });
      const [document] = await chrome.scripting.executeScript({
        target: { tabId: tab.id, frameIds: [0] },
        world: "ISOLATED",
        func: () => ({
          origin: location.origin,
          action: window.document.forms[0].action,
        }),
      });
      try {
        await request("authenticate", { role: "browser", bearer: pairBearer,
          build: "extension-0.0.0",
        });
        const { ticket } = await request("prepare_fill", {
          tab_id: tab.id,
          document_id: document.documentId,
          ...document.result,
          nonce: crypto.randomUUID(),
          fields: "both",
        });
        const data = await request("redeem_fill", { ticket });
        return (
          data.username === "synthetic-user" &&
          data.password === "synthetic-password"
        );
      } finally {
        port.disconnect();
      }
    });
    assert.equal(receiptLost, true);
    await verifyStorage();
    process.stdout.write("received without ack\n");
  },
);
