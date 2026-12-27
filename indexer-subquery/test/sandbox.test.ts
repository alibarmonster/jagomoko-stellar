// Replays recorded testnet events (test/fixtures/events.json) two ways and expects identical entities:
// - through dist/index.js, the SubQuery bundle, loaded in a vm2 NodeVM with the options SubQuery's
//   sandbox uses (@subql/node-core IndexerSandbox), against an in-memory stand-in for its `store`;
// - through indexer-stellar itself (decoder, handlers, MemoryStore).
// Run `bun run build` first (`bun run test` does).
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { xdr, type rpc } from "@stellar/stellar-sdk";
import { beforeAll, describe, expect, it } from "vitest";
import "../../indexer-stellar/src/handlers/index.js";
import { indexer, processEvent } from "../../indexer-stellar/src/shim/envio.js";
import { decodeEvent, toIndexedEvent } from "../../indexer-stellar/src/rpc/decode.js";
import { MemoryStore } from "../../indexer-stellar/src/store/memory.js";
import { MODEL } from "../src/generated/model.js";
import { toRow } from "../src/store.js";

type Recorded = { id: string; contractId: string; topic: string[]; value: string; ledger: number; ledgerClosedAt: string; txHash: string };
const fixture = JSON.parse(readFileSync(new URL("./fixtures/events.json", import.meta.url), "utf8")) as {
  contracts: Record<string, string>;
  events: Recorded[];
};
const scVal = (b64: string) => xdr.ScVal.fromXDR(b64, "base64");
const root = fileURLToPath(new URL("..", import.meta.url));

/** What SubQuery's store keeps: entity data by entity and id, handed out as copies. */
class FakeSubqlStore {
  readonly rows = new Map<string, Map<string, Record<string, unknown>>>();
  async get(entity: string, id: string) {
    const row = this.rows.get(entity)?.get(id);
    return row ? { ...row } : undefined;
  }
  async set(entity: string, id: string, data: Record<string, unknown>) {
    if (data.id !== id) throw new Error(`${entity}: id ${id} does not match data.id ${String(data.id)}`);
    if (!this.rows.has(entity)) this.rows.set(entity, new Map());
    this.rows.get(entity)!.set(id, { ...data });
  }
  async remove(entity: string, id: string) {
    this.rows.get(entity)?.delete(id);
  }
}

function loadBundle(store: FakeSubqlStore): { handleEvent: (e: unknown) => Promise<void> } {
  const { NodeVM } = createRequire(import.meta.url)("vm2");
  const vm = new NodeVM({
    console: "redirect",
    wasm: false,
    sandbox: { atob },
    require: { builtin: ["assert", "buffer", "crypto", "util", "path", "url", "stream"], external: true, context: "sandbox" },
    wrapper: "commonjs",
    sourceExtensions: ["js", "cjs"],
  });
  vm.setGlobal("URL", URL);
  vm.freeze(store, "store");
  const quiet = () => {};
  vm.freeze({ info: quiet, warn: quiet, error: quiet, debug: quiet }, "logger");
  const file = `${root}dist/index.js`;
  return vm.run(readFileSync(file, "utf8"), file);
}

/** A SubQuery SorobanEvent: the RPC event with SubQuery's extra fields (null until it links them). */
const asSubqlEvent = (e: Recorded) => ({
  id: e.id,
  type: "contract",
  contractId: { toString: () => e.contractId },
  topic: e.topic.map(scVal),
  value: scVal(e.value),
  ledger: null,
  transaction: null,
  operation: null,
  ledgerClosedAt: e.ledgerClosedAt,
  txHash: e.txHash,
  inSuccessfulContractCall: true,
});

describe("the SubQuery bundle in SubQuery's sandbox", () => {
  const subql = new FakeSubqlStore();
  const reference = new MemoryStore();

  beforeAll(async () => {
    execFileSync("node", ["scripts/build.mjs"], { cwd: root, stdio: "pipe" });
    const bundle = loadBundle(subql);
    for (const e of fixture.events) await bundle.handleEvent(asSubqlEvent(e));

    indexer.chains[0] = Object.fromEntries(Object.entries(fixture.contracts).map(([id, name]) => [name, { addresses: [id] }]));
    for (const e of fixture.events) {
      const raw = {
        id: e.id,
        contractId: { contractId: () => e.contractId },
        topic: e.topic.map(scVal),
        value: scVal(e.value),
        ledger: e.ledger,
        ledgerClosedAt: e.ledgerClosedAt,
        txHash: e.txHash,
      } as unknown as rpc.Api.EventResponse;
      const decoded = decodeEvent(raw, fixture.contracts, { warn: () => {} });
      if (!decoded) continue;
      const tx = await reference.begin();
      await processEvent(tx, toIndexedEvent(raw, decoded), { debug() {}, info() {}, warn() {}, error() {} });
      await tx.commit();
    }
  });

  it("indexes the recorded events", () => {
    expect(fixture.events.length).toBeGreaterThan(50);
    expect(reference.getAll("Creator").length).toBeGreaterThan(0);
  });

  for (const entity of Object.keys(MODEL)) {
    it(`writes the same ${entity} rows as indexer-stellar`, () => {
      const got = [...(subql.rows.get(entity)?.values() ?? [])].map((r) => toRow(entity, r)).sort((a, b) => a.id.localeCompare(b.id));
      const want = reference
        .getAll(entity)
        .map((r) => toRow(entity, Object.fromEntries(Object.entries(r).map(([k, v]) => [MODEL[entity]![k]?.kind === "relation" ? `${MODEL[entity]![k]!.field}Id` : k, v]))))
        .sort((a, b) => a.id.localeCompare(b.id));
      expect(got).toEqual(want);
    });
  }
});
