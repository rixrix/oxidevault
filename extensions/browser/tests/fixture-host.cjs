// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
// This synthetic executable is copied to a temporary directory by browser-smoke.mjs.
const fs = require("node:fs");
const path = require("node:path");
const littleEndian = require("node:os").endianness() === "LE";
const bytes = (count) => {
  const buffer = Buffer.alloc(count);
  let offset = 0;
  while (offset < count) {
    const size = fs.readSync(0, buffer, offset, count - offset);
    if (size === 0) process.exit(offset === 0 ? 0 : 1);
    offset += size;
  }
  return buffer;
};
let authenticated = false;
async function reply(request) {
  switch (request.op) {
    case "pair_begin":
      return { code: "123456" };
    case "pair_confirm":
      if (request.code === "123456") return { bearer: "a".repeat(64) };
      break;
    case "authenticate":
      if (request.role === "browser" && request.bearer === "a".repeat(64) && /^[A-Za-z0-9.+_-]{1,128}$/.test(request.build)) {
        authenticated = true;
        return { build: "0.0.0-fixture" };
      }
      break;
    case "prepare_fill":
      if (!authenticated || request.fields !== "both") break;
      fs.writeFileSync(path.join(__dirname, "fixture-prepared"), "prepared");
      for (let n = 0; n < 400; n++) {
        if (fs.existsSync(path.join(__dirname, "fixture-permit")))
          return { ticket: "synthetic-ticket" };
        await new Promise((r) => setTimeout(r, 20));
      }
      break;
    case "redeem_fill":
      if (authenticated && request.ticket === "synthetic-ticket")
        return { username: "synthetic-user", password: "synthetic-password" };
      break;
    case "fill_ack":
      if (fs.existsSync(path.join(__dirname, "fixture-drop-ack")))
        process.exit(0);
      if (
        authenticated &&
        request.receipt === "received" &&
        request.outcome === "filled"
      )
        return {};
      break;
  }
  throw new Error("Unexpected fixture request");
}
(async () => {
  for (;;) {
    const header = bytes(4),
      size = littleEndian ? header.readUInt32LE() : header.readUInt32BE();
    if (!size || size > 65536) process.exit(1);
    const request = JSON.parse(bytes(size).toString("utf8"));
    const data = Buffer.from(
      JSON.stringify({
        id: request.id,
        v: 4,
        ok: true,
        result: await reply(request),
      }),
    );
    if (littleEndian) header.writeUInt32LE(data.length);
    else header.writeUInt32BE(data.length);
    fs.writeSync(1, Buffer.concat([header, data]));
  }
})().catch(() => process.exit(1));
