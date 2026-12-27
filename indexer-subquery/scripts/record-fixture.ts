// bun scripts/record-fixture.ts: saves every event of the indexed contracts, from the deployment's
// start ledger to now, as test/fixtures/events.json (ScVals as base64 XDR). test/sandbox.test.ts
// replays them. Run it while the start ledger is still inside Soroban RPC's ~7 day retention.
import { writeFileSync } from "node:fs";
import { rpc } from "@stellar/stellar-sdk";
import { indexedContracts, loadDeployment } from "../../indexer-stellar/src/deployment.ts";

const RPC_URL = process.env.RPC_URL ?? "https://soroban-testnet.stellar.org";
const deployment = loadDeployment(new URL("../../indexer-stellar/deployment.json", import.meta.url));
const ids = Object.keys(indexedContracts(deployment));
const server = new rpc.Server(RPC_URL);

// getEvents takes at most 5 contract ids per filter
const filters: rpc.Api.EventFilter[] = [];
for (let i = 0; i < ids.length; i += 5) filters.push({ type: "contract", contractIds: ids.slice(i, i + 5) });

type Recorded = { id: string; contractId: string; topic: string[]; value: string; ledger: number; ledgerClosedAt: string; txHash: string };
const out: Recorded[] = [];
let page = await server.getEvents({ startLedger: deployment.startLedger, filters, limit: 200 });
for (;;) {
  for (const e of page.events) {
    out.push({
      id: e.id,
      contractId: e.contractId!.contractId(),
      topic: e.topic.map((t) => t.toXDR("base64")),
      value: e.value.toXDR("base64"),
      ledger: e.ledger,
      ledgerClosedAt: e.ledgerClosedAt,
      txHash: e.txHash,
    });
  }
  if (page.events.length === 0) break;
  page = await server.getEvents({ cursor: page.cursor, filters, limit: 200 });
}
writeFileSync(
  new URL("../test/fixtures/events.json", import.meta.url),
  JSON.stringify({ startLedger: deployment.startLedger, contracts: indexedContracts(deployment), events: out }, null, 1) + "\n",
);
console.log(`recorded ${out.length} events (ledgers ${out[0]?.ledger}..${out.at(-1)?.ledger})`);
