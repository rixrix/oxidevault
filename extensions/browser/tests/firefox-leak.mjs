// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
// The Firefox leak matrix: Allow, Deny and navigation during approval against the real
// desktop and the compiled native host, with every surface inspected after each.
//
// The scenarios, scanner and controls are shared with the Chromium matrix.
//
// The desktop window belongs to the GPUI integration test, so this starts that test.
// Build first: the extension, oxidevault-native-host and oxidevault-cli.
// Exit status: 0 passed, 77 not run (missing Firefox or desktop test), other nonzero failed.
// Set FIREFOX_EXECUTABLE to choose a binary.
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { NOT_RUN, findFirefox, notRunMessage } from "./firefox-fixture.mjs";

const firefox = findFirefox();
if (!firefox.executable) {
  console.log(notRunMessage(firefox, " (Firefox leak matrix)"));
  process.exit(NOT_RUN);
}
const workspace = fileURLToPath(new URL("../../../", import.meta.url));
const testName = "firefox_leak_matrix_through_the_desktop";
const result = spawnSync(
  "cargo",
  [
    "test",
    "--locked",
    "-p",
    "oxidevault-app",
    "--test",
    "browser_e2e",
    "--",
    "--ignored",
    "--exact",
    testName,
    "--color", "never",
    "--format", "pretty",
  ],
  {
    cwd: workspace,
    stdio: ["inherit", "pipe", "inherit"],
    encoding: "utf8",
    env: {
      ...process.env,
      FIREFOX_EXECUTABLE: firefox.executable,
    },
  },
);
if (result.stdout) process.stdout.write(result.stdout);
if (result.error || result.status !== 0) process.exit(result.status || 1);
// Cargo succeeds when the selected test is compiled out. A completed, named test
// is required for a qualification pass (the desktop currently requires macOS arm64).
if (!result.stdout.split(/\r?\n/).includes("test " + testName + " ... ok")) {
  console.error("NOT RUN: the Firefox desktop matrix needs the macOS arm64 debug test target.");
  process.exit(NOT_RUN);
}
