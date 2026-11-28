// Adds a `sha256` field to every platform entry of Tauri's latest.json and
// writes SHA256SUMS.txt. ArcaCast refuses to install an update whose SHA-256
// does not match this value (on top of the Ed25519 signature check).
//
// usage: node scripts/add-sha256.mjs <dir-with-latest.json-and-assets>
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync, existsSync, readdirSync } from "node:fs";
import { basename, join } from "node:path";

const dir = process.argv[2];
if (!dir) {
  console.error("usage: node scripts/add-sha256.mjs <dir>");
  process.exit(1);
}

const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");

const manifestPath = join(dir, "latest.json");
const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));

for (const [key, platform] of Object.entries(manifest.platforms ?? {})) {
  const name = decodeURIComponent(basename(new URL(platform.url).pathname));
  // GitHub replaces spaces with dots in asset names.
  const candidates = [name, name.replace(/ /g, ".")];
  const file = candidates.map((n) => join(dir, n)).find(existsSync);
  if (!file) {
    console.error(`missing asset for ${key}: ${name}`);
    process.exit(1);
  }
  platform.sha256 = sha256(file);
  console.log(`${key}: ${platform.sha256}  ${name}`);
}
writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + "\n");

const sums = readdirSync(dir)
  .filter((f) => f !== "SHA256SUMS.txt")
  .sort()
  .map((f) => `${sha256(join(dir, f))}  ${f}`)
  .join("\n");
writeFileSync(join(dir, "SHA256SUMS.txt"), sums + "\n");
console.log("wrote SHA256SUMS.txt");
