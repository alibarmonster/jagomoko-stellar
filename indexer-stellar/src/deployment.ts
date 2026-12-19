// The deployed contract ids, from deployment.json (synced from contracts-stellar by
// scripts/sync-deployment.mjs, so the worker image does not need the contracts folder).
import { readFileSync } from "node:fs";
import { StrKey } from "@stellar/stellar-sdk";
import { INDEXED_CONTRACTS } from "./rpc/events.js";

export type Deployment = { readonly network: string; readonly startLedger: number; readonly contracts: Readonly<Record<string, string>> };

export const DEFAULT_DEPLOYMENT = new URL("../deployment.json", import.meta.url);

export function loadDeployment(path: string | URL = DEFAULT_DEPLOYMENT): Deployment {
  const d = JSON.parse(readFileSync(path, "utf8")) as Deployment;
  if (!Number.isInteger(d.startLedger) || d.startLedger <= 0) throw new Error(`${String(path)}: bad startLedger`);
  if (typeof d.contracts !== "object" || d.contracts === null) throw new Error(`${String(path)}: no contracts`);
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
