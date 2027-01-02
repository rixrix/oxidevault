// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// Standalone browser qualification against a synthetic stdio helper.
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { withBrowser } from "./browser-fixture.mjs";
import { CHROMIUM_ID, pageFunctionSource } from "./built.mjs";
import { ENTRIES } from "../lib/messages.ts";
import { describe } from "../lib/state.ts";

await withBrowser(
  {},
  async ({
    context,
    ui,
    worker,
    page,
    url,
    temporary,
    registration,
    command,
    waitState,
    triggerAction,
    until,
  }) => {
    const welcome = "chrome-extension://" + CHROMIUM_ID + "/welcome.html";
    await until(() => context.pages().some(tab => tab.url() === welcome));
    const guide = context.pages().filter(tab => tab.url() === welcome);
    await guide[0].waitForSelector("ol li");
    assert.equal(guide.length, 1);
    assert.equal(await guide[0].locator("ol li").count(), 3);
    await guide[0].goto("chrome-extension://" + CHROMIUM_ID + "/options.html");
    await guide[0].waitForSelector("#commands li");
    const shortcuts = await guide[0].locator("#commands").innerText();
    assert.match(shortcuts, /Fill this login/);
    const guidance = await guide[0].locator("#states").textContent();
    for (const entry of Object.values(ENTRIES)) {
      assert.ok(guidance.includes(entry.heading) && guidance.includes(entry.hint));
    }
    await guide[0].close();
    await page.bringToFront();
    await triggerAction();
    await page.evaluate(() => document.dispatchEvent(new KeyboardEvent("keydown", {
      key: "F", altKey: true, shiftKey: true, bubbles: true,
    })));
    await delay(200);
    assert.equal((await command("state")).phase, "idle");
    await command("pair");
    await waitState("compare");
    assert.equal((await command("state")).code, "123456");
    await command("confirm");
    await waitState("paired");
    for (const scenario of [
      "fill",
      "shadowed form properties",
      "shadowed document.forms",
      "same-origin reload",
      "changed action",
      "replaced field",
      "lost acknowledgement",
    ]) {
      await page.goto(url);
      await triggerAction();
      await page.evaluate(() => {
        window.submits = 0;
        document.addEventListener("submit", (e) => {
          e.preventDefault();
          window.submits++;
        });
      });
      const permit = path.join(temporary, "fixture-permit"),
        prepared = path.join(temporary, "fixture-prepared");
      await fs.rm(permit, { force: true });
      await fs.rm(prepared, { force: true });
      if (scenario === "lost acknowledgement")
        await fs.writeFile(path.join(temporary, "fixture-drop-ack"), "yes");
      if (scenario === "shadowed form properties")
        await page.evaluate(() => {
          // Controls with these names shadow form.action and form.elements.
          for (const name of ["action", "elements"]) {
            const input = document.createElement("input");
            input.type = "hidden";
            input.name = name;
            input.value = "https://different.invalid/";
            document.forms[0].append(input);
          }
        });
      if (scenario === "shadowed document.forms")
        await page.evaluate(() => {
          // An element named "forms" shadows document.forms. Its unparseable action
          // must not stop the fill, and it has no fields, so it is no second candidate.
          const decoy = document.createElement("form");
          decoy.name = "forms";
          decoy.setAttribute("action", "https://[");
          document.body.append(decoy);
          if (document.forms !== decoy) throw new Error("document.forms is not shadowed");
        });
      await command("fill");
      await until(() =>
        fs.access(prepared).then(
          () => true,
          () => false,
        ),
      );
      if (scenario === "same-origin reload") await page.reload();
      if (scenario === "changed action")
        await page.evaluate(() => (document.forms[0].action = "/different"));
      if (scenario === "replaced field")
        await page.evaluate(() => {
          const f = document.querySelector("input");
          f.replaceWith(f.cloneNode());
        });
      await fs.writeFile(permit, "go");
      const delivered = [
        "fill",
        "shadowed form properties",
        "shadowed document.forms",
        "lost acknowledgement",
      ].includes(scenario);
      await waitState(
        scenario === "lost acknowledgement"
          ? "delivery_unknown"
          : delivered
            ? "filled"
            : "document_changed",
      );
      if (delivered) {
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
        const stored = await worker.evaluate(() => chrome.storage.local.get());
        assert.deepEqual(Object.keys(stored), ["pairBearer"]);
      } else {
        assert.equal(
          await page.evaluate(() =>
            [...document.querySelectorAll("input")].every(
              (el) => el.value === "",
            ),
          ),
          true,
        );
      }
    }
    // The Firefox build cannot load here. Run its page function, as serialised from the
    // built Firefox background, against this real document with shadowed form properties.
    let firefoxPage = "the Firefox build was absent, so its page function was not run";
    let firefoxSource;
    try {
      firefoxSource = await pageFunctionSource("firefox");
    } catch (error) {
      if (process.env.OXIDEVAULT_REQUIRE_FIREFOX_BUILD) throw error;
    }
    if (firefoxSource) {
      await page.goto(url);
      assert.deepEqual(
        await page.evaluate(
          ([source, origin]) => {
            for (const name of ["action", "elements"]) {
              const input = document.createElement("input");
              input.type = "hidden";
              input.name = name;
              input.value = "https://different.invalid/";
              document.forms[0].append(input);
            }
            const visit = (0, eval)("(" + source + ")");
            const login = { username: "synthetic-user", password: "synthetic-word" };
            const prepared = visit("prepare", "n1", origin, null);
            const ready = visit("check", "n1", origin, null);
            document.forms[0].setAttribute("action", "/different");
            const changed = visit("fill", "n1", origin, login);
            const empty = [...document.querySelectorAll("input:not([type=hidden])")]
              .every((input) => input.value === "");
            document.forms[0].setAttribute("action", "/session");
            visit("prepare", "n2", origin, null);
            const filled = visit("fill", "n2", origin, login);
            return [
              prepared.action === origin + "/session",
              ready,
              changed,
              empty,
              filled,
              document.querySelector("input[type=password]").value === login.password,
            ];
          },
          [firefoxSource, new URL(url).origin],
        ),
        [true, "ready", "cancelled_before_write", true, "filled", true],
      );
      firefoxPage = "the Firefox build's page function passed the shadowed form case in this document";
    }
    // ---- Task 7.6: the popup in a real browser ----
    const popupUrl = "chrome-extension://" + CHROMIUM_ID + "/popup.html";
    const MARKERS = ["synthetic-user", "synthetic-password", "synthetic-ticket"];

    // Closing the popup does not cancel. The background keeps the request, and a reopened
    // popup shows the waiting state with less time left.
    await page.goto(url);
    await triggerAction();
    const permit = path.join(temporary, "fixture-permit"),
      prepared = path.join(temporary, "fixture-prepared");
    await fs.rm(permit, { force: true });
    await fs.rm(prepared, { force: true });
    await command("fill");
    await until(() => fs.access(prepared).then(() => true, () => false));
    const remainingOf = (popup) =>
      popup.evaluate(() => {
        const [m, s] = document.getElementById("countdown").textContent.split(" ")[0].split(":");
        return Number(m) * 60 + Number(s);
      });
    const shown = await context.newPage();
    await shown.goto(popupUrl);
    await shown.waitForFunction(() => document.querySelector("h1")?.textContent === "Waiting for approval");
    assert.match(await shown.locator("#countdown").textContent(), /^(0:[0-5]\d|1:00) left$/);
    assert.equal(await shown.locator("progress").getAttribute("aria-label"), "Approval time left");
    const first = await remainingOf(shown);
    const pending = await shown.evaluate(() => document.body.innerText);
    for (const marker of MARKERS) assert.equal(pending.includes(marker), false);
    assert.equal(await shown.evaluate(() => document.activeElement?.id), "primary");
    assert.equal(
      await shown.evaluate(() => document.querySelector(".logo").naturalWidth > 0),
      true,
      "the logo loads",
    );
    await shown.close({ runBeforeUnload: true });
    await delay(2200);
    assert.equal((await command("state")).phase, "desktop_approval", "closing the popup leaves the request pending");
    const reopened = await context.newPage();
    await reopened.goto(popupUrl);
    await reopened.waitForFunction(() => document.querySelector("h1")?.textContent === "Waiting for approval");
    const second = await remainingOf(reopened);
    assert.ok(second < first && second <= 60 && second > 0, "remaining " + first + " then " + second);
    await reopened.close();
    // The explicit Cancel control still ends it.
    const cancelPopup = await context.newPage();
    await cancelPopup.goto(popupUrl);
    await cancelPopup.waitForFunction(() => document.querySelector("h1")?.textContent === "Waiting for approval");
    await cancelPopup.getByRole("button", { name: "Cancel" }).click();
    await waitState("cancelled");
    await cancelPopup.close();
    assert.equal(await fs.access(permit).then(() => true, () => false), false);
    assert.equal(
      await page.evaluate(
        () => [...document.querySelectorAll("input")].every((el) => el.value === ""),
      ),
      true,
      "the form stays empty",
    );

    // Every state, drawn from a scripted background report. Each state has named controls,
    // is reachable by keyboard, moves focus to its primary action and holds no login text.
    const stub = await context.newPage();
    await stub.addInitScript(() => {
      window.__sent = [];
      window.__report = { paired: true, phase: "idle" };
      chrome.runtime.connect = () => ({
        onMessage: { addListener(fn) { window.pushReport = fn; fn(window.__report); } },
        onDisconnect: { addListener() {} },
      });
      const real = chrome.runtime.sendMessage.bind(chrome.runtime);
      chrome.runtime.sendMessage = (message) => {
        window.__sent.push(message.op);
        return ["open", "seen", "state"].includes(message.op)
          ? Promise.resolve(window.__report)
          : real(message);
      };
      chrome.tabs.query = async () => [{ id: 7, url: "https://login.example.test/start" }];
    });
    await stub.goto(popupUrl);
    const states = [
      ["idle", { paired: false }],
      ["idle", {}],
      ...Object.keys(ENTRIES)
        .filter((id) => !["not_paired", "ready", "background_unavailable"].includes(id))
        .map((id) => [id, {}]),
      ["compare", { code: "123456" }],
    ];
    for (const [phase, extra] of states) {
      const report = { paired: true, phase, ...extra };
      const expected = describe({
        report,
        page: { secure: true, host: "login.example.test" },
        elapsed: 0,
        session: false,
      });
      await stub.evaluate((r) => window.pushReport(window.__report = r), report);
      await stub.waitForFunction(
        (heading) => document.querySelector("h1")?.textContent === heading,
        expected.heading,
      );
      assert.equal(await stub.locator("#origin").textContent(), "https://login.example.test");
      if (expected.id === "not_paired") assert.equal(await stub.locator("ol li").count(), 3);
      const label = phase + "/" + expected.id;
      const audit = await stub.evaluate(() => {
        const visible = (el) => !el.hidden && el.getClientRects().length > 0;
        const controls = [...document.querySelectorAll("button, a[href], input, select, textarea, [tabindex], progress, output")].filter(visible);
        const named = controls.map((el) => {
          const name = (el.getAttribute("aria-label") || el.textContent || "").trim();
          return [el.tagName.toLowerCase(), name];
        });
        return { named, text: document.body.innerText, active: document.activeElement?.id, heading: document.querySelector("h1").textContent };
      });
      assert.ok(audit.named.every(([, name]) => name.length > 0), label + " has an unnamed control");
      assert.equal(audit.active, "primary", label + ": focus moves to the primary action");
      for (const marker of MARKERS) assert.equal(audit.text.includes(marker), false, label);
      assert.doesNotMatch(audit.text, /\b[a-z]+_[a-z_]+\b/, label + " shows a raw code");
      // Every button is reachable by Tab, in order, and nothing else takes focus.
      const buttons = await stub.locator("button").count();
      assert.ok(buttons >= 1 && buttons <= 2, label + ": " + buttons + " buttons");
      const reached = new Set();
      for (let n = 0; n < buttons + 1; n++) {
        await stub.keyboard.press("Tab");
        reached.add(await stub.evaluate(() => document.activeElement?.textContent));
      }
      const labels = await stub.locator("button").allTextContents();
      for (const text of labels) assert.ok(reached.has(text), label + ": " + text + " is not reachable by Tab");
      await stub.evaluate(() => document.getElementById("primary")?.focus());
    }
    // Enter on the primary action sends its operation.
    await stub.evaluate(() => window.pushReport(window.__report = { paired: true, phase: "idle" }));
    await stub.waitForFunction(() => document.querySelector("h1")?.textContent === "Ready to fill");
    await stub.evaluate(() => {
      window.__sent.length = 0;
      chrome.runtime.sendMessage = (m) => {
        window.__sent.push(m.op);
        return Promise.resolve(window.__report);
      };
    });
    await stub.locator("#primary").focus();
    await stub.keyboard.press("Enter");
    assert.ok((await stub.evaluate(() => window.__sent)).includes("fill"));
    // Colour scheme: the same document follows the browser's light and dark setting.
    for (const scheme of ["light", "dark"]) {
      await stub.emulateMedia({ colorScheme: scheme });
      const background = await stub.evaluate(() => getComputedStyle(document.body).backgroundColor);
      assert.equal(background, scheme === "dark" ? "rgb(23, 20, 17)" : "rgb(251, 249, 246)");
    }
    await stub.close();

    await fs.unlink(registration);
    await command("fill");
    await waitState("native_unavailable");
    console.log(
      "Browser " +
        context.browser().version() +
        ": synthetic pairing, fill, shadowed form properties, reload, changed action, replaced control, lost acknowledgement and unavailable helper passed. Chromium activated the toolbar action through CDP. Desktop consent used a synthetic helper. Also, " +
        firefoxPage +
        ".",
    );
  },
);
