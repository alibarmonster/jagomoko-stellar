// Live check, skipped unless COMPARE_INDEXERS=1: every data function must answer the same from Hasura
// over indexer-stellar and from the SubQuery deployment (indexer-subquery) once both have indexed the
// same ledgers. Local setup: indexer-stellar/docker-compose.dev.yml + the indexer worker (Hasura on
// :8080) and indexer-subquery/docker-compose.yml (SubQuery on :3001).
//   COMPARE_INDEXERS=1 npx vitest run src/lib/data/indexers.live.test.ts
import { afterAll, describe, expect, it } from "vitest";
import { clearQueryCache } from "../server/gql-cache";
import {
  fetchBoard,
  fetchClips,
  fetchJury,
  fetchMarkets,
  fetchMembers,
  fetchMine,
  fetchProtocol,
  fetchRealm,
  fetchRealms,
  fetchStatus,
  handleTaken,
} from "./indexer";

const HASURA = { INDEXER_KIND: "hasura", INDEXER_GRAPHQL_URL: process.env.HASURA_URL ?? "http://localhost:8080/v1/graphql", INDEXER_GRAPHQL_SECRET: "testing" };
const SUBQUERY = { INDEXER_KIND: "subquery", INDEXER_GRAPHQL_URL: process.env.SUBQUERY_URL ?? "http://localhost:3001", INDEXER_GRAPHQL_SECRET: "" };
const saved = { ...process.env };
afterAll(() => {
  process.env = saved;
});

/** `now` is the clock at read time, not indexed data. */
const withoutClock = <T>(v: T): T => (v && typeof v === "object" && "now" in v ? { ...v, now: 0 } : v);

async function both<T>(read: () => Promise<T>): Promise<[T, T]> {
  Object.assign(process.env, HASURA);
  clearQueryCache();
  const a = withoutClock(await read());
  Object.assign(process.env, SUBQUERY);
  clearQueryCache();
  const b = withoutClock(await read());
  return [a, b];
}

// a viewer who backed, joined a battle and is in a guild (seed-viewer-knight)
const VIEWER = process.env.COMPARE_VIEWER ?? "GBLTQIQZVG3LGF6M7OUFSIQ5N5X3B7H5O63KD2QVT5OF4BT7C7HPSVUZ";

describe.skipIf(process.env.COMPARE_INDEXERS !== "1")("Hasura and SubQuery answer alike", () => {
  const cases: [string, () => Promise<unknown>][] = [
    ["fetchRealm", () => fetchRealm("neonblade")],
    ["fetchRealm (second creator)", () => fetchRealm("pixelpriya")],
    ["fetchMembers", () => fetchMembers("neonblade")],
    ["fetchClips", () => fetchClips("neonblade")],
    ["fetchRealms", () => fetchRealms()],
    ["fetchBoard", () => fetchBoard()],
    ["fetchJury", () => fetchJury()],
    ["fetchMarkets", () => fetchMarkets()],
    ["fetchMine", () => fetchMine(VIEWER)],
    ["fetchProtocol", () => fetchProtocol()],
    ["handleTaken", () => handleTaken("neonblade")],
  ];
  for (const [label, read] of cases) {
    it(label, async () => {
      const [hasura, subquery] = await both(read);
      expect(subquery).toEqual(hasura);
    });
  }

  it("fetchStatus reports the same progress shape", async () => {
    const [hasura, subquery] = await both(fetchStatus);
    expect(subquery.processedBlock).toBeGreaterThan(0);
    expect(hasura.processedBlock).toBeGreaterThan(0);
  });
});
