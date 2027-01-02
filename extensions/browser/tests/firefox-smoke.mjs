// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// Firefox qualification against the scripted stdio helper. It loads the built Firefox output
// as a temporary add-on in a real Firefox 153 or later and drives it over the browser's own
// remote protocol, so it needs no extra package.
//
// Exit status: 0 passed, 1 failed, 77 not run because no usable Firefox was found.
// Set FIREFOX_EXECUTABLE to choose a binary. Set FIREFOX_HEADED=1 to watch the run.
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import path from "node:path";
import { NOT_RUN, findFirefox, notRunMessage, withFirefox } from "./firefox-fixture.mjs";

const firefox = findFirefox();
if (!firefox.executable) {
  console.log(notRunMessage(firefox));
  process.exit(NOT_RUN);
}

await withFirefox(
  firefox,
  {},
  async ({
    version,
    call,
    evaluate,
    chrome,
    ui,
    page,
    temporary,
    registration,
    open,
    command,
    waitState,
    inPage,
    until,
    triggerAction,
  }) => {
    const exists = (file) =>
      fs.access(file).then(
        () => true,
        () => false,
      );

    await open();
    await triggerAction();
    await inPage("document.dispatchEvent(new KeyboardEvent('keydown', {key:'F', altKey:true, shiftKey:true, bubbles:true})); return true;");
    assert.equal((await command("state")).phase, "idle");
    await command("pair");
    await waitState("compare");
    assert.equal((await command("state")).code, "123456");
    await command("confirm");
    await waitState("paired");
    const scenarios = [
      "shortcut",
      "fill",
      "shadowed form properties",
      "same-origin reload",
      "changed action",
      "replaced field",
      "lost acknowledgement",
    ];
    for (const scenario of scenarios) {
      await open();
      if (scenario !== "shortcut") await triggerAction();
      await inPage(
        "window.submits = 0; document.addEventListener('submit', (e) => { e.preventDefault(); window.submits++; }); return true;",
      );
      const permit = path.join(temporary, "fixture-permit"),
        prepared = path.join(temporary, "fixture-prepared");
      await fs.rm(permit, { force: true });
      await fs.rm(prepared, { force: true });
      if (scenario === "lost acknowledgement")
        await fs.writeFile(path.join(temporary, "fixture-drop-ack"), "yes");
      if (scenario === "shadowed form properties")
        await inPage(
          "for (const name of ['action', 'elements']) { const input = document.createElement('input'); input.type = 'hidden'; input.name = name; input.value = 'https://different.invalid/'; document.forms[0].append(input); } return true;",
        );
      if (scenario === "shortcut") {
        // Fire the registered browser command without claiming a physical keypress.
        assert.equal(await evaluate(chrome, `JSON.stringify((() => {
          const key = document.querySelector('#ext-keyset-id-browser_oxidevault_dev key[key="F" i][modifiers="alt,shift"]');
          if (!key) return false;
          key.doCommand();
          return true;
        })())`), true);
      } else await command("fill");
      await until(() => exists(prepared), "the fill request");
      if (scenario === "same-origin reload")
        await call("browsingContext.reload", { context: page, wait: "complete" });
      if (scenario === "changed action")
        await inPage("document.forms[0].setAttribute('action', '/different'); return true;");
      if (scenario === "replaced field")
        await inPage("const f = document.querySelector('input'); f.replaceWith(f.cloneNode()); return true;");
      await fs.writeFile(permit, "go");
      const delivered = ["shortcut", "fill", "shadowed form properties", "lost acknowledgement"].includes(scenario);
      await waitState(
        scenario === "lost acknowledgement"
          ? "delivery_unknown"
          : delivered
            ? "filled"
            : "document_changed",
      );
      if (delivered) {
        assert.equal(
          await inPage(
            "return document.querySelector('input[type=password]').value === 'synthetic-password' && document.querySelector('input[autocomplete=username]').value === 'synthetic-user' && window.submits === 0;",
          ),
          true,
          scenario,
        );
        // The popup that shows the outcome has no fill. The next one that opens on the page
        // must offer it again, through its own button.
        const primary = () =>
          evaluate(ui, "Promise.resolve(JSON.stringify(document.getElementById('primary')?.dataset.op ?? null))");
        const heading = () =>
          evaluate(ui, "Promise.resolve(JSON.stringify(document.querySelector('h1')?.textContent ?? null))");
        await until(
          async () => ["Filled", "Delivery not confirmed"].includes(await heading()),
          "the outcome in the popup",
        );
        await call("browsingContext.reload", { context: ui, wait: "complete" });
        await until(async () => (await primary()) === "fill", "the fill button in the next popup");
      } else {
        assert.equal(
          await inPage(
            "return [...document.querySelectorAll('input:not([type=hidden])')].every((el) => el.value === '');",
          ),
          true,
          scenario,
        );
      }
      // The pair credential lives in session storage only, and no login is stored anywhere.
      assert.deepEqual(
        await evaluate(
          ui,
          "Promise.all([browser.storage.local.get(), browser.storage.session.get()]).then(([local, session]) => JSON.stringify([Object.keys(local), Object.keys(session), JSON.stringify([local, session]).includes('synthetic-')]))",
        ),
        [[], ["pairBearer"], false],
      );
    }
    await fs.unlink(registration);
    await open();
    await triggerAction();
    await command("fill");
    await waitState("native_unavailable");
    // The popup page names the failure, carries the logo and has the primary action named.
    // Not run here: no Firefox is installed on the build machine.
    await until(
      async () =>
        (await evaluate(ui, "Promise.resolve(JSON.stringify(document.querySelector('h1')?.textContent))")) ===
        "Browser helper missing",
      "the popup heading",
    );
    assert.deepEqual(
      await evaluate(
        ui,
        "Promise.resolve(JSON.stringify([document.querySelector('.logo').naturalWidth > 0, document.getElementById('primary')?.textContent, document.activeElement?.id]))",
      ),
      [true, "Try again", "primary"],
    );
    console.log(
      "Firefox " +
        version +
        ": synthetic pairing, " +
        scenarios.join(", ") +
        " and unavailable helper passed with the temporary add-on. The toolbar button was clicked through the privileged window. Desktop consent used a synthetic helper.",
    );
  },
);
