// node scripts/publish.mjs: uploads the project (project.yaml, schema.graphql, dist/index.js) to
// SubQuery's IPFS and prints the CID to deploy on OnFinality.
// `subql publish` would first rebuild dist/index.js with its own webpack setup, replacing the
// sandbox-ready bundle from scripts/build.mjs, so this calls the CLI's upload step directly.
// SUBQL_ACCESS_TOKEN is sent if set (the upload also works without it).
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const { uploadToIpfs } = require("@subql/cli/lib/controller/publish-controller");

const manifest = fileURLToPath(new URL("../project.yaml", import.meta.url));
if (!existsSync(fileURLToPath(new URL("../dist/index.js", import.meta.url)))) {
  console.error("dist/index.js is missing: run `bun run build` first");
  process.exit(1);
}
const files = await uploadToIpfs([manifest], process.env.SUBQL_ACCESS_TOKEN?.trim() || undefined);
for (const [file, cid] of files) if (file) console.log(`${file}: ${cid}`);
