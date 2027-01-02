// @see docs/specs/430-browser-fill/spec.md [FR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
// Serve one synthetic login form over loopback HTTPS for the browser steps of the
// local access walkthrough. The certificate is made for this run, lasts one day and
// is written to a temporary folder that is removed on exit. Nothing is submitted
// anywhere: the form posts back to this process, which only reports that it arrived.
//
// Usage: node fixtures/local-access/login-page.mjs [port]
import { execFileSync } from "node:child_process";
import { createHash, X509Certificate } from "node:crypto";
import fs from "node:fs";
import https from "node:https";
import { tmpdir } from "node:os";
import path from "node:path";

const port = Number(process.argv[2] ?? 8443);
if (!Number.isInteger(port) || port < 1024 || port > 65535) {
  console.error("Use a port from 1024 to 65535.");
  process.exit(2);
}

const folder = fs.mkdtempSync(path.join(tmpdir(), "oxidevault-login-page-"));
const key = path.join(folder, "key.pem");
const cert = path.join(folder, "cert.pem");
process.on("exit", () => fs.rmSync(folder, { recursive: true, force: true }));
process.on("SIGINT", () => process.exit(0));
process.on("SIGTERM", () => process.exit(0));

execFileSync(
  "openssl",
  [
    "req",
    "-x509",
    "-newkey",
    "rsa:2048",
    "-keyout",
    key,
    "-out",
    cert,
    "-days",
    "1",
    "-nodes",
    "-subj",
    "/CN=127.0.0.1",
    "-addext",
    "subjectAltName=IP:127.0.0.1",
  ],
  { stdio: "ignore" },
);

const page = `<!doctype html>
<meta charset="utf-8">
<title>Synthetic login</title>
<h1>Synthetic login</h1>
<p>This page is served from this computer for the local access walkthrough.</p>
<form action="/session" method="post">
  <p><label>User name <input name="user" autocomplete="username"></label></p>
  <p><label>Password <input name="secret" type="password" autocomplete="current-password"></label></p>
  <p><button>Sign in</button></p>
</form>`;

const steps = new Map([
  ["/username", page.replace(/  <p><label>Password.*\n/, "")],
  ["/password", page.replace(/  <p><label>User name.*\n/, "")],
  ["/formless", page.replace(/<form[^>]*>|<\/form>|  <p><button>.*\n/g, "")],
]);

const server = https.createServer(
  { key: fs.readFileSync(key), cert: fs.readFileSync(cert) },
  (request, response) => {
    if (request.method === "POST") {
      // Drain and discard the body. The walkthrough never needs its content.
      request.resume();
      console.log("The form was submitted.");
      response.writeHead(200, { "content-type": "text/plain; charset=utf-8" });
      response.end("Submitted. Nothing was stored.\n");
      return;
    }
    response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    response.end(steps.get(request.url) ?? page);
  },
);

// The hash of this run's public key. `browser-demo.mjs` gives it to the test browser so the
// page opens without a certificate warning. It identifies no secret.
const spki = createHash("sha256")
  .update(new X509Certificate(fs.readFileSync(cert)).publicKey.export({ type: "spki", format: "der" }))
  .digest("base64");

server.listen(port, "127.0.0.1", () => {
  console.log(`Synthetic login page: https://127.0.0.1:${port}/login`);
  console.log(`Certificate key hash: ${spki}`);
  console.log("Press Ctrl-C to stop.");
});
