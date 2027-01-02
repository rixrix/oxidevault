// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// Step-by-step driver for an attended run against the real desktop app. Each line on stdin is
// one step; each step prints one line on stdout. It prints states and whether the synthetic
// login was filled, never a field value. Start it with CHROMIUM_HEADED=1 to watch.
//
// Usage: node desktop-steps.mjs <native host> <access folder> < steps
//   action          run the toolbar action on the login page
//   click <op>      press a popup button (pair, confirm, ...)
//   send <op>       send an extension message and print its answer's phase
//   fire <op>       send an extension message without waiting for the answer
//   state           print the extension's phase and error
//   fields          print whether the login fields hold the synthetic login
//   reload | goto <path> | close | open     change the login tab
//   shot <file>     save a screenshot of the login page; popshot <file> of the popup
//   quit
import { createInterface } from "node:readline";
import { withBrowser } from "./browser-fixture.mjs";

const [nativeHost, accessRoot] = process.argv.slice(2);
const say = (text) => process.stdout.write(text + "\n");
await withBrowser({ nativeHost, accessRoot }, async (b) => {
  let page = b.page;
  const summary = (state) =>
    JSON.stringify({ phase: state?.phase, error: state?.error, code: state?.code });
  say("origin " + b.url);
  for await (const line of createInterface({ input: process.stdin, terminal: false })) {
    const [step, ...rest] = line.trim().split(" ");
    const arg = rest.join(" ");
    try {
      if (step === "quit") break;
      else if (step === "action") {
        // The toolbar action on the current login tab, also after it was closed and reopened.
        // It belongs to the login page, also when a person left another tab in front.
        await page.bringToFront();
        const cdp = await b.context.browser().newBrowserCDPSession();
        try {
          const { targetInfos } = await cdp.send("Target.getTargets", { filter: [{ type: "tab" }] });
          const tab = targetInfos.find((t) => t.type === "tab" && t.url === page.url());
          await cdp.send("Extensions.triggerAction", {
            id: new URL(b.ui.url()).host,
            targetId: tab.targetId,
          });
        } finally {
          await cdp.detach();
        }
        // The steps press the buttons of a popup page in a tab. Load it again, as a popup
        // that opens on the login page does.
        // The first one can still show the last outcome. The next one is ready.
        for (let opened = 0; opened < 2; opened++) {
          await b.ui.reload();
          await new Promise((resolve) => setTimeout(resolve, 300));
        }
        say("ok action");
      }
      else if (step === "click")
        (await b.ui.locator('button[data-op="' + arg + '"]').evaluate((e) => e.click()),
        say("ok click " + arg));
      else if (step === "send") say("sent " + arg + " " + summary(await b.command(arg)));
      else if (step === "fire") (void b.command(arg).catch(() => {}), say("ok fire " + arg));
      else if (step === "state") say("state " + summary(await b.command("state")));
      else if (step === "fields")
        say(
          "fields " +
            JSON.stringify(
              await page.evaluate(() => ({
                user: document.querySelector("input[autocomplete=username]")?.value === "synthetic-user",
                password: document.querySelector("input[type=password]")?.value === "synthetic-password",
                empty:
                  !document.querySelector("input[autocomplete=username]")?.value &&
                  !document.querySelector("input[type=password]")?.value,
              })),
            ),
        );
      else if (step === "reload") (await page.reload(), say("ok reload"));
      else if (step === "goto") (await page.goto(b.url + arg), say("ok goto " + page.url()));
      else if (step === "close") (await page.close(), say("ok close"));
      else if (step === "open")
        ((page = await b.context.newPage()), await page.goto(b.url), say("ok open"));
      else if (step === "front") (await page.bringToFront(), say("ok front"));
      else if (step === "shot") (await page.screenshot({ path: arg }), say("ok shot"));
      else if (step === "popshot") (await b.ui.screenshot({ path: arg }), say("ok popshot"));
      else say("unknown " + step);
    } catch (error) {
      say("error " + step + " " + String(error.message).split("\n")[0].slice(0, 160));
    }
  }
});
