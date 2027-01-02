// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// Step-by-step Firefox driver for an attended run against the real desktop app. The steps and
// output match desktop-steps.mjs. Start it with FIREFOX_HEADED=1 to watch.
//
// Usage: node firefox-steps.mjs <native host> <access folder> < steps
import fs from "node:fs/promises";
import { createInterface } from "node:readline";
import { findFirefox, notRunMessage, withFirefox, NOT_RUN } from "./firefox-fixture.mjs";

const [nativeHost, accessRoot] = process.argv.slice(2);
const say = (text) => process.stdout.write(text + "\n");
const firefox = findFirefox();
if (!firefox.executable) {
  say(notRunMessage(firefox));
  process.exit(NOT_RUN);
}
await withFirefox(firefox, { nativeHost, accessRoot }, async (b) => {
  const summary = (state) =>
    JSON.stringify({ phase: state?.phase, error: state?.error, code: state?.code });
  const shot = async (context, file) => {
    const { data } = await b.call("browsingContext.captureScreenshot", { context });
    await fs.writeFile(file, Buffer.from(data, "base64"));
  };
  await b.open();
  say("origin " + b.url + " firefox " + b.version);
  for await (const line of createInterface({ input: process.stdin, terminal: false })) {
    const [step, ...rest] = line.trim().split(" ");
    const arg = rest.join(" ");
    try {
      if (step === "quit") break;
      else if (step === "action") {
        // A visible Firefox keeps the extensions panel open after the first click, and a second
        // click then fails. Close every open panel first.
        await b.evaluate(
          b.chrome,
          "(() => { document.querySelectorAll('panel').forEach((p) => { if (p.state === 'open' || p.state === 'showing') p.hidePopup?.(); }); return JSON.stringify(true); })()",
        );
        await new Promise((resolve) => setTimeout(resolve, 400));
        // The action belongs to the login page, also when a person left another tab in front.
        await b.call("browsingContext.activate", { context: b.page });
        await b.triggerAction();
        // The steps press the buttons of a popup page in a tab. Load it again, as a popup
        // that opens on the login page does.
        // The first one can still show the last outcome. The next one is ready.
        for (let opened = 0; opened < 2; opened++) {
          await b.call("browsingContext.reload", { context: b.ui, wait: "complete" });
          await new Promise((resolve) => setTimeout(resolve, 300));
        }
        say("ok action");
      }
      else if (step === "click")
        (await b.evaluate(
          b.ui,
          "(() => { document.querySelector('button[data-op=\"" + arg + "\"]').click(); return JSON.stringify(true); })()",
        ),
        say("ok click " + arg));
      else if (step === "send") say("sent " + arg + " " + summary(await b.command(arg)));
      else if (step === "fire") (void b.command(arg).catch(() => {}), say("ok fire " + arg));
      else if (step === "state") say("state " + summary(await b.command("state")));
      else if (step === "fields")
        say(
          "fields " +
            JSON.stringify(
              await b.inPage(
                "const u = document.querySelector('input[autocomplete=username]')?.value;" +
                  "const p = document.querySelector('input[type=password]')?.value;" +
                  "return { user: u === 'synthetic-user', password: p === 'synthetic-password', empty: !u && !p };",
              ),
            ),
        );
      else if (step === "reload")
        (await b.call("browsingContext.reload", { context: b.page, wait: "complete" }),
        say("ok reload"));
      else if (step === "goto") (await b.open(b.url + arg.replace(/^\//, "")), say("ok goto"));
      else if (step === "close")
        (await b.call("browsingContext.close", { context: b.page }), say("ok close"));
      else if (step === "open") (await b.reopen(), say("ok open"));
      else if (step === "shot") (await shot(b.page, arg), say("ok shot"));
      else if (step === "popshot") (await shot(b.ui, arg), say("ok popshot"));
      else say("unknown " + step);
    } catch (error) {
      say("error " + step + " " + String(error.message).split("\n")[0].slice(0, 160));
    }
  }
});
