// Stands in for indexer-stellar/src/deployment.ts inside the SubQuery bundle (scripts/build.mjs
// redirects it here): the sandbox has no `fs`, so the deployment is bundled as JSON instead of read
// from disk. Same exports and checks.
import { StrKey } from "@stellar/stellar-sdk";
import json from "../../indexer-stellar/deployment.json";
import { INDEXED_CONTRACTS } from "../../indexer-stellar/src/rpc/events.js";

export type Deployment = { readonly network: string; readonly startLedger: number; readonly contracts: Readonly<Record<string, string>> };

export const DEFAULT_DEPLOYMENT = "indexer-stellar/deployment.json (bundled)";

export function loadDeployment(): Deployment {
  const d = json as Deployment;
  if (!Number.isInteger(d.startLedger) || d.startLedger <= 0) throw new Error("deployment.json: bad startLedger");
  if (typeof d.contracts !== "object" || d.contracts === null) throw new Error("deployment.json: no contracts");
  return d;
}

/** C… id → contract name, for the indexed contracts only. Throws if one is missing or malformed. */
export function indexedContracts(d: Deployment): Record<string, string> {
  const out: Record<string, string> = {};
  for (const name of INDEXED_CONTRACTS) {
    const id = d.contracts[name];
    if (id === undefined || !StrKey.isValidContract(id)) throw new Error(`deployment has no valid ${name} contract id`);
    out[id] = name;
  }
  return out;
}

/** For `indexer.chains[0]`: handlers look contract addresses up by name (Jury tells quests from battles). */
export function chainConfig(d: Deployment): Record<string, { addresses: readonly string[] }> {
  return Object.fromEntries(Object.entries(indexedContracts(d)).map(([id, name]) => [name, { addresses: [id] }]));
}
