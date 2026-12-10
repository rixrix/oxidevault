import assert from "node:assert/strict";
import fs from "node:fs/promises";
import { createHash } from "node:crypto";
import test from "node:test";
import { openHost } from "../native.mjs";

const manifest = JSON.parse(
  await fs.readFile(new URL("../manifest.json", import.meta.url)),
);
test("development ID is stable and ordinary pages cannot call or monitor the extension", () => {
  assert.deepEqual(manifest.permissions.toSorted(), [
    "activeTab",
    "nativeMessaging",
    "scripting",
    "storage",
  ]);
  for (const property of [
    "host_permissions",
    "content_scripts",
    "externally_connectable",
    "web_accessible_resources",
  ]) {
    assert.equal(manifest[property], undefined);
  }
  const id = createHash("sha256")
    .update(Buffer.from(manifest.key, "base64"))
    .digest("hex")
    .slice(0, 32)
    .replace(/[0-9a-f]/g, (n) => String.fromCharCode(97 + parseInt(n, 16)));
  assert.equal(id, "bnalilkmbijhjcklmbgpdcbaldnjdfna");
});

function fixture() {
  let message, disconnected, sent;
  const port = {
    onMessage: {
      addListener(fn) {
        message = fn;
      },
    },
    onDisconnect: {
      addListener(fn) {
        disconnected = fn;
      },
    },
    postMessage(envelope) {
      sent = envelope;
    },
    disconnect() {},
  };
  return {
    host: openHost(() => port),
    message: (body) => message(body),
    disconnect: () => disconnected(),
    envelope: () => sent,
  };
}

test("only the matching v1 response completes its outstanding operation", async () => {
  const stub = fixture();
  const pending = stub.host.request("prepare_fill", {
    origin: "https://example.test",
  });
  const envelope = stub.envelope();
  assert.equal(envelope.v, 1);
  assert.equal(envelope.origin, "https://example.test");
  await assert.rejects(stub.host.request("redeem_fill"), /busy/);
  stub.message({
    v: 1,
    id: envelope.id,
    ok: true,
    result: { ticket: "fixture" },
  });
  assert.deepEqual(await pending, { ticket: "fixture" });
  const stale = stub.host.request("redeem_fill", { ticket: "fixture" });
  stub.message({
    v: 1,
    id: envelope.id,
    ok: true,
    result: { ticket: "unexpected" },
  });
  await assert.rejects(stale, /invalid_response/);
  await assert.rejects(stub.host.request("fill_ack"), /native_unavailable/);
});

test("unrecognized host errors never propagate arbitrary host text", async () => {
  const stub = fixture();
  const pending = stub.host.request("authenticate");
  stub.message({
    v: 1,
    id: stub.envelope().id,
    ok: false,
    code: "synthetic backend details",
  });
  await assert.rejects(pending, { message: "native_error" });
  stub.host.close();
});
