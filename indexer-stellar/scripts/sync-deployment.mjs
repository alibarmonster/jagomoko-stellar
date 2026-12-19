// Copies what the worker needs from contracts-stellar/deployments/<network>.json into
// indexer-stellar/deployment.json (committed), so the worker image doesn't need the contracts folder.
// Run after every deploy: `bun run sync-deployment` (or `node scripts/sync-deployment.mjs [network]`).
import { readFileSync, writeFileSync } from "node:fs";

const network = process.argv[2] ?? "testnet";
const source = new URL(`../../contracts-stellar/deployments/${network}.json`, import.meta.url);
const target = new URL("../deployment.json", import.meta.url);

const d = JSON.parse(readFileSync(source, "utf8"));
if (!Number.isInteger(d.startLedger) || typeof d.contracts !== "object") throw new Error(`${source.pathname}: missing startLedger or contracts`);
const out = { network: d.network, startLedger: d.startLedger, contracts: d.contracts };
writeFileSync(target, `${JSON.stringify(out, null, 2)}\n`);
console.log(`wrote ${target.pathname} (${network}, startLedger ${d.startLedger}, ${Object.keys(d.contracts).length} contracts)`);
