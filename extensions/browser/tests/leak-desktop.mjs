// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// The leak matrix for one browser against the real desktop. Spawned by the GPUI integration
// test, which owns the desktop window: stdin and stdout are the coordination pipe between
// the two. Fixture values and the comparison code travel only through this private pipe.
//
// Arguments: browser (chromium or firefox), native host, desktop profile folder, terminal client. Exit status: 0 passed, 1 failed, 77 not run.
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import path from "node:path";
import { createInterface } from "node:readline";
import { NOT_RUN, findFirefox, notRunMessage } from "./firefox-fixture.mjs";
import { withChromiumDriver, withFirefoxDriver } from "./leak-drivers.mjs";
import {
  EXPECTED,
  Ledger,
  SCENARIOS,
  allMarkers,
  inspect,
  makeRun,
  redact,
  writeHostWrapper,
} from "./leak.mjs";

const [browser, nativeHost, accessRoot, cli] = process.argv.slice(2);
assert.ok(["chromium", "firefox"].includes(browser) && nativeHost && accessRoot && cli);

let firefox;
if (browser === "firefox") {
  firefox = findFirefox();
  if (!firefox.executable) {
    console.error(notRunMessage(firefox, " (Firefox leak matrix)"));
    process.exit(NOT_RUN);
  }
}

const commands = createInterface({ input: process.stdin, terminal: false })[Symbol.asyncIterator]();
async function wait(command) {
  const next = await commands.next();
  assert.equal(next.value, command);
}
const say = (line) => process.stdout.write(line + "\n");

const run = makeRun();
const ledger = new Ledger();
try {
  const parent = path.dirname(accessRoot);
  const { wrapper, log } = await writeHostWrapper(parent, nativeHost, run.control);
  const cliScratch = path.join(parent, "terminal-scratch");
  await fs.mkdir(cliScratch);

  const matrix = async (driver) => {
    say("origins " + driver.origins.join(" "));
    say(JSON.stringify(run.cases));
    await wait("enroll");
    await driver.goto(driver.origins[0] + "/");
    await driver.triggerAction();
    await driver.command("pair");
    await driver.waitState("compare");
    say("code " + (await driver.command("state")).code);
    await wait("confirm");
    await driver.command("confirm");
    await driver.waitState("paired");
    for (const [index, scenario] of SCENARIOS.entries()) {
      const origin = driver.origins[index];
      await driver.goto(origin + "/");
      await driver.triggerAction();
      await driver.command("fill");
      await driver.waitState("desktop_approval");
      say("request " + scenario);
      if (scenario === "navigation") {
        // A top-level navigation to another document of the same origin, while the
        // desktop still shows the request.
        await wait("navigate");
        await driver.goto(origin + "/next");
        say("navigated");
      }
      await driver.waitState(EXPECTED[scenario].phase);
      say("settled " + scenario);
      await wait("scan " + scenario);
      await inspect({
        driver,
        scenario,
        ordinal: index + 1,
        run,
        ledger,
        paths: { hostLog: log, home: driver.home, cli, cliScratch, accessRoot },
      });
      say("scanned " + scenario);
    }
  };
  if (browser === "firefox")
    await withFirefoxDriver(firefox, { nativeHost: wrapper, accessRoot, parent }, matrix);
  else await withChromiumDriver({ nativeHost: wrapper, accessRoot }, matrix);
} catch (error) {
  console.error(
    "Leak matrix stopped: " +
      redact(error?.message ?? error, allMarkers(run).concat(run.control)).split("\n")[0],
  );
  process.exitCode = 1;
}
if (ledger.rows.length > 0) console.error("\n" + ledger.render() + "\n");
const failed = ledger.failed;
if (failed.length > 0) {
  for (const row of failed)
    console.error("FAILED: " + [row.browser, row.scenario, row.surface, row.scan, row.control].join(" / "));
  process.exitCode = 1;
}
say(process.exitCode ? "failed" : "passed");
