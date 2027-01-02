// @see docs/specs/430-browser-fill/spec.md [FR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
// One command for the browser part of the local access walkthrough: start the synthetic
// loopback HTTPS login page, then open a test browser on it with the built extension loaded.
// The browser uses a fresh profile inside the walkthrough's temporary home, never your own.
// It never downloads a browser. Node built-ins only.
//
// Usage: node fixtures/local-access/browser-demo.mjs [options]
//   --browser <path>     Chromium-family executable. Also OXIDEVAULT_BROWSER.
//   --extension <dir>    Built Chromium extension. Default: extensions/browser/.output/chrome-mv3
//   --home <dir>         Home folder the desktop runs with. Default: the sibling `home` of
//                        OXIDEVAULT_ACCESS_DIR
//   --port <n>           Login page port. Default 8443.
//   --dry-run            Print what would run, start and stop only the login page.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const EXTENSION_ID = "bnalilkmbijhjcklmbgpdcbaldnjdfna";

// Preferred first: builds that still accept a command-line extension switch or the debugging
// command. Each name is the folder the desktop's Register action writes into.
const CANDIDATES = [
  ["/Applications/Chromium.app/Contents/MacOS/Chromium", "Chromium"],
  [
    "/Applications/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
    "Google/Chrome",
  ],
  ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "Google/Chrome"],
  ["/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge", "Microsoft Edge"],
];

function fail(message, status = 1) {
  console.error(`browser-demo: ${message}`);
  process.exit(status);
}

function parse(argv) {
  const options = { dryRun: false, port: 8443 };
  for (let i = 0; i < argv.length; i++) {
    const name = argv[i];
    const value = () => argv[++i] ?? fail(`${name} needs a value.`, 2);
    if (name === "--dry-run") options.dryRun = true;
    else if (name === "--browser") options.browser = value();
    else if (name === "--extension") options.extension = value();
    else if (name === "--home") options.home = value();
    else if (name === "--port") options.port = Number(value());
    else fail(`Unknown option ${name}.`, 2);
  }
  if (!Number.isInteger(options.port) || options.port < 1024 || options.port > 65535) {
    fail("Use a port from 1024 to 65535.", 2);
  }
  return options;
}

function findBrowser(explicit) {
  const named = explicit ?? process.env.OXIDEVAULT_BROWSER;
  if (named) {
    if (!path.isAbsolute(named) || !fs.existsSync(named)) {
      fail(`The browser ${JSON.stringify(named)} is not an existing absolute path.`);
    }
    const folder = /Edge/.test(named)
      ? "Microsoft Edge"
      : /Chromium/.test(named)
        ? "Chromium"
        : "Google/Chrome";
    return { executable: named, folder };
  }
  for (const [executable, folder] of CANDIDATES) {
    if (fs.existsSync(executable)) return { executable, folder };
  }
  console.error(
    "browser-demo: no Chromium-family browser found in /Applications (Chromium, Google Chrome for Testing,\n" +
      "Google Chrome or Microsoft Edge). Install one, or set OXIDEVAULT_BROWSER to the full path of its\n" +
      "executable. This helper never downloads a browser.",
  );
  process.exit(1);
}

const options = parse(process.argv.slice(2));
const browser = findBrowser(options.browser);

const extension = path.resolve(
  options.extension ?? process.env.OXIDEVAULT_EXTENSION ?? path.join(here, "../../extensions/browser/.output/chrome-mv3"),
);
if (!fs.existsSync(path.join(extension, "manifest.json"))) {
  fail(
    `No built extension at ${extension}.\n` +
      "Build it with `npm ci --ignore-scripts && npm run build:chromium` in extensions/browser,\n" +
      "or pass --extension with the bundle's Contents/Resources/browser folder.",
  );
}

const access = process.env.OXIDEVAULT_ACCESS_DIR;
if (!access && !options.home) {
  fail("Set OXIDEVAULT_ACCESS_DIR as for the desktop, or pass --home with the desktop's HOME.", 2);
}
const home = path.resolve(options.home ?? path.join(path.dirname(access), "home"));
// The desktop registers its helper inside the browser's data folder, so the test browser must
// use that folder under the same home.
const profile = path.join(home, "Library/Application Support", browser.folder);

// The promise above holds only for a home that is not yours. Refuse your own home, and a
// profile folder this script did not create. The desktop may have registered its helper in
// an otherwise empty folder first, which is the only content that is accepted.
const MARKER = ".oxidevault-demo-profile";
function realPath(target) {
  try {
    return fs.realpathSync(target);
  } catch {
    return path.resolve(target);
  }
}
if (realPath(home) === realPath(os.homedir())) {
  fail("--home is your own home folder. Use a separate, temporary home so your browser profile is never touched.", 2);
}
if (fs.existsSync(profile) && !fs.existsSync(path.join(profile, MARKER))) {
  const others = fs.readdirSync(profile).filter((name) => name !== "NativeMessagingHosts");
  if (others.length > 0) {
    fail(`${profile} exists and this script did not create it. Use a fresh home, or remove that folder if it is a test one.`, 2);
  }
}

// Start the login page and read its address and certificate key hash.
const page = spawn(process.execPath, [path.join(here, "login-page.mjs"), String(options.port)], {
  stdio: ["ignore", "pipe", "inherit"],
});
let browserProcess;
let stopping = false;
function stop(status) {
  if (stopping) return;
  stopping = true;
  if (browserProcess && browserProcess.exitCode === null) browserProcess.kill("SIGTERM");
  page.kill("SIGTERM");
  page.once("exit", () => process.exit(status));
  setTimeout(() => process.exit(status), 3000).unref();
}
process.on("SIGINT", () => stop(0));
process.on("SIGTERM", () => stop(0));
page.on("exit", (code) => {
  if (!stopping) fail(`The login page stopped (status ${code}). Is the port in use, or OpenSSL missing?`);
});

const found = await new Promise((resolve) => {
  let text = "";
  const timer = setTimeout(() => resolve(null), 15000);
  page.stdout.on("data", (chunk) => {
    text += chunk;
    const url = /Synthetic login page: (\S+)/.exec(text);
    const spki = /Certificate key hash: (\S+)/.exec(text);
    if (url && spki) {
      clearTimeout(timer);
      resolve({ url: url[1], spki: spki[1] });
    }
  });
});
if (!found) {
  page.kill("SIGTERM");
  fail("The login page did not start within 15 seconds.");
}
console.log(`Login page: ${found.url}`);

const args = [
  `--user-data-dir=${profile}`,
  "--no-first-run",
  "--no-default-browser-check",
  "--enable-unsafe-extension-debugging",
  "--remote-debugging-pipe",
  `--ignore-certificate-errors-spki-list=${found.spki}`,
  found.url,
];
const env = {
  ...process.env,
  HOME: home,
  CFFIXED_USER_HOME: home,
  ...(access ? { OXIDEVAULT_ACCESS_DIR: path.resolve(access) } : {}),
};

if (options.dryRun) {
  console.log("Dry run. Would start:");
  console.log(`  ${JSON.stringify(browser.executable)}`);
  for (const arg of args) console.log(`    ${JSON.stringify(arg)}`);
  console.log(`  with HOME=${home}`);
  console.log(`  and the extension loaded from ${extension} (id ${EXTENSION_ID})`);
  stop(0);
} else {
  fs.mkdirSync(profile, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(profile, MARKER), "Created by browser-demo.mjs. Safe to remove.\n", { mode: 0o600 });
  browserProcess = spawn(browser.executable, args, {
    env,
    // The debugging pipe: the browser reads commands on descriptor 3 and answers on 4.
    stdio: ["ignore", "ignore", "inherit", "pipe", "pipe"],
  });
  browserProcess.on("exit", () => {
    console.log("The test browser closed. Stopping the login page.");
    stop(0);
  });

  const manual = (why) => {
    console.log(`\nThe extension was not loaded automatically (${why}).`);
    console.log("Load it by hand in the test browser:");
    console.log("  1. Open chrome://extensions and turn on Developer mode.");
    console.log("  2. Choose Load unpacked, press Command-Shift-G and enter:");
    console.log(`     ${extension}`);
  };
  const loaded = await new Promise((resolve) => {
    const pipe = browserProcess.stdio[4];
    let buffer = "";
    const timer = setTimeout(() => resolve({ error: "no answer in 15 seconds" }), 15000);
    pipe.on("data", (chunk) => {
      buffer += chunk.toString("utf8");
      for (let end; (end = buffer.indexOf("\0")) >= 0; ) {
        const message = buffer.slice(0, end);
        buffer = buffer.slice(end + 1);
        try {
          const reply = JSON.parse(message);
          if (reply.id !== 1) continue;
          clearTimeout(timer);
          if (reply.result?.id === EXTENSION_ID) resolve({ ok: true });
          else resolve({ error: reply.error?.message ?? "an unexpected answer" });
        } catch {
          // Ignore a message that is not JSON.
        }
      }
    });
    browserProcess.stdio[3].write(
      JSON.stringify({ id: 1, method: "Extensions.loadUnpacked", params: { path: extension } }) + "\0",
    );
  });
  if (loaded.ok) {
    console.log("OxideVault extension loaded. Pin it from the puzzle-piece menu so its button stays visible.");
  } else {
    manual(loaded.error);
  }
  console.log("Press Ctrl-C here, or quit the test browser, to stop.");
}
