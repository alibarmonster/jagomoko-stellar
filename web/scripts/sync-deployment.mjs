// Copies the Soroban deployment into the web app, so every contract id comes from one place.
//
//   scripts/deploy.sh testnet      (in ../contracts-stellar)
//   bun run sync:deployment        (or `node scripts/sync-deployment.mjs [network]`)
//
// Reads contracts-stellar/deployments/<network>.json (written by deploy.sh), writes
// src/lib/chain/deployment.json (committed). The indexer has its own copy (indexer-stellar/deployment.json).
import { existsSync, readFileSync, writeFileSync } from "node:fs";

const network = process.argv[2] ?? "testnet";
const source = new URL(`../../contracts-stellar/deployments/${network}.json`, import.meta.url);
const target = new URL("../src/lib/chain/deployment.json", import.meta.url);

if (!existsSync(source)) {
  console.error(`No deployment found at ${source.pathname}. Run contracts-stellar/scripts/deploy.sh first.`);
  process.exit(1);
}

const raw = JSON.parse(readFileSync(source, "utf8"));
const CONTRACT_ID = /^C[A-Z2-7]{55}$/;
// the web reads these (lib/chain/config.ts); the first nine are required, the rest switch a feature on
const REQUIRED = ["CreatorRegistry", "Character", "SplitVault", "Jury", "QuestEscrow", "PredictionBattle", "CommunityTreasury", "MockUSDC", "XLM"];
const OPTIONAL = ["ClipBoard", "PracticeFaucet", "MockYieldVault", "MockLstLeg", "PoolVault", "Reflector"];

const contracts = {};
for (const name of [...REQUIRED, ...OPTIONAL]) {
  const id = raw.contracts?.[name];
  if (id === undefined && OPTIONAL.includes(name)) continue;
  if (typeof id !== "string" || !CONTRACT_ID.test(id)) {
    console.error(`${source.pathname}: ${name} is missing or not a contract id`);
    process.exit(1);
  }
  contracts[name] = id;
}

const out = { network: raw.network ?? network, startLedger: raw.startLedger, contracts };
writeFileSync(target, `${JSON.stringify(out, null, 2)}\n`);
console.log(`wrote ${target.pathname} (${out.network}, ${Object.keys(contracts).length} contracts)`);
