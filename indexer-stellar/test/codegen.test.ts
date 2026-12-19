import { readFileSync } from "node:fs";
import { describe, it } from "vitest";
import { generateEntities } from "../src/codegen.js";

const SDL = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");

describe("entity codegen", () => {
  const out = generateEntities(SDL);

  it("committed_entities_match_schema", (t) => {
    const committed = readFileSync(new URL("../src/generated/entities.ts", import.meta.url), "utf8");
    t.expect(committed, "run `bun run codegen` after editing schema.graphql").toBe(out);
  });

  it("enums_become_string_unions", (t) => {
    t.expect(out).toContain(`export type Role = "Knight" | "Seer" | "Judge" | "Bard";`);
    t.expect(out).toContain(`export type Verdict = "None" | "Yes" | "No" | "Invalid";`);
  });

  it("fields_map_like_envio", (t) => {
    const creator = out.slice(out.indexOf("export type Creator = {"), out.indexOf("};", out.indexOf("export type Creator = {")));
    t.expect(creator).toContain("readonly id: string;");
    t.expect(creator).toContain("readonly totalReceived: bigint;");
    t.expect(creator).toContain("readonly creatorBps: number;");
    t.expect(creator).toContain("readonly pendingEffectiveAt: bigint | undefined;");
    t.expect(creator).toContain("readonly handleSanitized: boolean;");
    t.expect(creator).toContain("readonly jago_id: string | undefined;");
    t.expect(creator).not.toContain("members");
    t.expect(out).toContain("readonly jurors: readonly string[];");
    t.expect(out).toContain("readonly status: MarketStatus;");
    t.expect(out).toMatch(/export const ENTITY_NAMES = \[\n {2}"Protocol",\n {2}"Creator",/);
  });
});
