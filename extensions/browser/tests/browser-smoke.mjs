// Standalone browser qualification against a synthetic stdio helper.
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import path from "node:path";
import { withBrowser } from "./browser-fixture.mjs";
import { pageFunctionSource } from "./built.mjs";

await withBrowser(
  {},
  async ({
    context,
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
    await triggerAction();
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
