// The indexer worker: create the tables, expose them through Hasura, load the snapshot into an empty
// database, then poll Stellar RPC for the jagomoko contracts' events every POLL_MS.
//
// Environment: DATABASE_URL (required), RPC_URL (default https://soroban-testnet.stellar.org),
// HASURA_URL + HASURA_ADMIN_SECRET (tracking is skipped without HASURA_URL), START_LEDGER (overrides
// deployment.json's startLedger when there is no cursor yet), POLL_MS (default 2000),
// SNAPSHOT_PATH (default snapshot/snapshot.sql.gz).
import "./handlers/index.js";
import { readFileSync } from "node:fs";
import { rpc } from "@stellar/stellar-sdk";
import pg from "pg";
import { chainConfig, indexedContracts, loadDeployment } from "./deployment.js";
import { trackAll } from "./hasura.js";
import { runOnce } from "./rpc/poller.js";
import { indexer, registry } from "./shim/envio.js";
import { DEFAULT_SNAPSHOT_PATH, loadSnapshotIfEmpty } from "./snapshot.js";
import { PgStore, poolDb } from "./store/pg.js";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function required(name: string): string {
  const v = process.env[name];
  if (!v) throw new Error(`${name} is not set`);
  return v;
}

function positiveInt(name: string, fallback: number): number {
  const raw = process.env[name];
  if (raw === undefined || raw === "") return fallback;
  const n = Number(raw);
  if (!Number.isInteger(n) || n <= 0) throw new Error(`${name} must be a positive integer, got ${raw}`);
  return n;
}

async function waitForHasura(url: string): Promise<void> {
  for (let attempt = 1; ; attempt++) {
    try {
      const res = await fetch(`${url.replace(/\/+$/, "")}/healthz`);
      if (res.ok) return;
    } catch {
      // not up yet
    }
    if (attempt >= 60) throw new Error(`Hasura at ${url} did not become healthy`);
    await sleep(2_000);
  }
}

async function main() {
  // the handlers import "envio" (tsconfig paths) and the poller this file's shim: if those ever
  // resolved to two module instances, every event would be skipped as having no handler
  const handlers = registry().size;
  if (handlers === 0) throw new Error("no event handlers registered");
  console.info(`${handlers} event handlers registered`);
  const deployment = loadDeployment();
  const contracts = indexedContracts(deployment);
  const rpcUrl = process.env.RPC_URL || "https://soroban-testnet.stellar.org";
  const startLedger = positiveInt("START_LEDGER", deployment.startLedger);
  const pollMs = positiveInt("POLL_MS", 2_000);
  const snapshotPath = process.env.SNAPSHOT_PATH || DEFAULT_SNAPSHOT_PATH;
  const sdl = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");

  const pool = new pg.Pool({ connectionString: required("DATABASE_URL") });
  const db = poolDb(pool);
  const store = new PgStore(db, sdl);
  await store.migrate();

  const hasuraUrl = process.env.HASURA_URL;
  if (hasuraUrl) {
    await waitForHasura(hasuraUrl);
    const added = await trackAll(sdl, { url: hasuraUrl, adminSecret: required("HASURA_ADMIN_SECRET"), extraTables: ["chain_metadata"] });
    console.info(`hasura: tracked ${added.tables.length} tables and ${added.relationships.length} relationships`);
  } else {
    console.info("hasura: HASURA_URL not set, skipping table tracking");
  }

  if (await loadSnapshotIfEmpty(db, sdl, snapshotPath)) console.info(`snapshot: loaded ${snapshotPath}`);

  indexer.chains[0] = chainConfig(deployment);
  const server = new rpc.Server(rpcUrl, { allowHttp: rpcUrl.startsWith("http://") });
  console.info(`indexing ${Object.keys(contracts).length} contracts on ${deployment.network} via ${rpcUrl}, from ledger ${(await store.cursor())?.ledger ?? startLedger}`);

  let stopping = false;
  for (const signal of ["SIGINT", "SIGTERM"] as const) process.on(signal, () => (stopping = true));
  while (!stopping) {
    try {
      const { processed, cursor } = await runOnce({ rpc: server, store, contracts, startLedger });
      if (processed > 0) console.info(`indexed ${processed} events (cursor ${cursor})`);
    } catch (err) {
      // nothing of the failed page was committed: the next tick retries it
      console.error("poll failed, retrying next tick:", err);
    }
    await sleep(pollMs);
  }
  await pool.end();
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
