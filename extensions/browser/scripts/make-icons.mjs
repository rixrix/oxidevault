// @see docs/specs/430-browser-fill/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
// Regenerate the toolbar icons from the desktop's icon source. Run on macOS:
//   node scripts/make-icons.mjs
// The PNGs are committed. The build only copies them, so it stays reproducible.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const KEEP = new Set(["IHDR", "PLTE", "tRNS", "IDAT", "IEND"]);

/** Copy only the critical chunks and transparency. Metadata chunks can carry URLs. */
export function stripPng(bytes) {
  const signature = bytes.subarray(0, 8);
  if (!signature.equals(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10])))
    throw new Error("not a PNG");
  const parts = [signature];
  for (let at = 8; at < bytes.length; ) {
    const length = bytes.readUInt32BE(at);
    const type = bytes.toString("latin1", at + 4, at + 8);
    const end = at + 12 + length;
    if (end > bytes.length) throw new Error("truncated PNG");
    if (KEEP.has(type)) parts.push(bytes.subarray(at, end));
    at = end;
  }
  return Buffer.concat(parts);
}

export const SIZES = [16, 32, 48, 128];
const here = path.dirname(fileURLToPath(import.meta.url));
const source = path.resolve(
  here,
  "../../../crates/oxidevault-app/packaging/macos/AppIcon.icns",
);
const output = path.resolve(here, "../public/icons");

fs.mkdirSync(output, { recursive: true });
for (const size of SIZES) {
  execFileSync(
    "sips",
    [
      "-s", "format", "png",
      "-z", String(size), String(size),
      source,
      "--out", path.join(output, size + ".png"),
    ],
    { stdio: "ignore" },
  );
  const file = path.join(output, size + ".png");
  fs.writeFileSync(file, stripPng(fs.readFileSync(file)));
}
console.log("Wrote " + SIZES.map((s) => s + ".png").join(", ") + " to public/icons.");
