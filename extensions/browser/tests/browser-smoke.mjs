// Standalone browser qualification against a synthetic stdio helper.
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import path from "node:path";
import { withBrowser } from "./browser-fixture.mjs";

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
      const delivered = ["fill", "lost acknowledgement"].includes(scenario);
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
    await fs.unlink(registration);
    await command("fill");
    await waitState("native_unavailable");
    console.log(
      "Browser " +
        context.browser().version() +
        ": synthetic pairing, fill, reload, changed action, replaced control, lost acknowledgement and unavailable helper passed. Chromium activated the toolbar action through CDP. Desktop consent used a synthetic helper.",
    );
  },
);
