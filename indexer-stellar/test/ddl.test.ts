import { readFileSync } from "node:fs";
import { PGlite } from "@electric-sql/pglite";
import { describe, it } from "vitest";
import { ddlFromSchema } from "../src/store/ddl.js";

const SDL = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");
const ddl = ddlFromSchema(SDL);

function createTable(table: string): string {
  const stmt = ddl.find((s) => s.startsWith(`create table if not exists "${table}" (`));
  if (!stmt) throw new Error(`no create table for ${table}`);
  return stmt;
}

/** column name -> its definition ("numeric not null", "text primary key", ...) */
function columns(table: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const m of createTable(table).matchAll(/^\s+"(\w+)" ([^,\n]+?),?$/gm)) out.set(m[1]!, m[2]!);
  return out;
}

describe("ddlFromSchema", () => {
  it("creator_table_has_bigint_numeric_columns", (t) => {
    const c = columns("Creator");
    t.expect(c.get("id")).toBe("text primary key");
    t.expect(c.get("totalReceived")).toBe("numeric not null");
    t.expect(c.get("treasuryYieldRealized")).toBe("numeric not null");
    t.expect(c.get("pendingEffectiveAt")).toBe("numeric");
    t.expect(c.get("creatorBps")).toBe("integer not null");
    t.expect(c.get("pendingCreatorBps")).toBe("integer");
    t.expect(c.get("handleSanitized")).toBe("boolean not null");
    t.expect(c.get("owner")).toBe("text not null");
  });

  it("enums_are_text_and_lists_are_jsonb", (t) => {
    t.expect(columns("Player").get("role")).toBe("text not null");
    t.expect(columns("Activity").get("kind")).toBe("text not null");
    t.expect(columns("JuryCase").get("jurors")).toBe("jsonb not null");
  });

  it("relation_becomes_id_column", (t) => {
    const quest = columns("Quest");
    t.expect(quest.get("creator_id")).toBe("text not null");
    t.expect(quest.get("juryCase_id")).toBe("text");
    t.expect(quest.has("creator")).toBe(false);
    t.expect(columns("Creator").get("jago_id")).toBe("text");
    t.expect(columns("Activity").get("creator_id")).toBe("text");
    t.expect(columns("Backing").get("backer_id")).toBe("text");
  });

  it("derived_fields_skipped", (t) => {
    const creator = columns("Creator");
    for (const derived of ["members", "bounties", "moderators", "deposits", "quests", "battles", "proposals", "activities"]) {
      t.expect(creator.has(derived), derived).toBe(false);
    }
    t.expect(columns("Player").has("xpEvents")).toBe(false);
    t.expect(columns("Quest").has("backings")).toBe(false);
  });

  it("every_entity_gets_a_table_with_exact_quoted_names", (t) => {
    const tables = ddl.flatMap((s) => [...s.matchAll(/^create table if not exists "(\w+)"/g)].map((m) => m[1]));
    t.expect(tables).toEqual([
      "Protocol", "Creator", "Moderator", "Player", "Member", "PendingXP", "PendingSource", "XPEvent", "Deposit", "VaultFlow",
      "Quest", "Backing", "Battle", "Position", "JuryCase", "JuryVote", "JuryParams", "Proposal", "ProposalVote", "Bounty",
      "BountyFunding", "Clip", "ClipVote", "Activity",
    ]);
  });

  it("indexes_created", (t) => {
    const indexes = ddl.filter((s) => s.startsWith("create index"));
    t.expect(indexes).toContain(`create index if not exists "Creator_owner" on "Creator" ("owner")`);
    t.expect(indexes).toContain(`create index if not exists "Creator_handleKey" on "Creator" ("handleKey")`);
    t.expect(indexes).toContain(`create index if not exists "Player_xp" on "Player" ("xp")`);
    t.expect(indexes).toContain(`create index if not exists "Quest_status" on "Quest" ("status")`);
    t.expect(indexes).toContain(`create index if not exists "Member_creator_id_guildXp" on "Member" ("creator_id", "guildXp" desc)`);
    t.expect(indexes).toContain(`create index if not exists "Activity_creator_id_timestamp" on "Activity" ("creator_id", "timestamp" desc)`);
    // one per @index field (22) plus the two composite ones
    t.expect(indexes).toHaveLength(24);
  });

  it("applies_to_postgres_and_is_idempotent", async (t) => {
    const db = new PGlite();
    for (let run = 0; run < 2; run++) for (const stmt of ddl) await db.exec(stmt);
    const { rows } = await db.query<{ table_name: string; column_name: string; data_type: string; is_nullable: string }>(
      `select table_name, column_name, data_type, is_nullable from information_schema.columns
       where table_schema = 'public' and table_name in ('Creator', 'JuryCase') order by table_name, ordinal_position`,
    );
    const col = (table: string, name: string) => rows.find((r) => r.table_name === table && r.column_name === name);
    t.expect(col("Creator", "totalReceived")).toMatchObject({ data_type: "numeric", is_nullable: "NO" });
    t.expect(col("Creator", "jago_id")).toMatchObject({ data_type: "text", is_nullable: "YES" });
    t.expect(col("JuryCase", "jurors")).toMatchObject({ data_type: "jsonb", is_nullable: "NO" });
    await db.close();
  });
});
