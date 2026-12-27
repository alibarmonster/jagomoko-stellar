import { readFileSync } from "node:fs";
import { parse, print } from "graphql";
import { describe, expect, it } from "vitest";
import { DERIVED_FIELDS, ENUM_FIELDS, LIST_FIELDS, TranslationError, fromSubquery, toSubquery } from "./subquery";

const same = (a: string, b: string) => expect(print(parse(a))).toBe(print(parse(b)));

describe("toSubquery", () => {
  it("re-spells a list query with where, order_by, limit and a relation", () => {
    same(
      toSubquery(`query Q($c: String!) {
        Quest(where: { creator_id: { _eq: $c } }, order_by: { createdAt: desc }, limit: 50) { id creator_id juryCase_id creator { handle } }
      }`).query,
      `query Q($c: String!) {
        Quest: quests(filter: { creatorId: { equalTo: $c } }, orderBy: [CREATED_AT_DESC], first: 50) {
          nodes { id creator_id: creatorId juryCase_id: juryCaseId creator { handle } }
        }
      }`,
    );
  });

  it("turns strings compared with enum fields into enum literals, and keeps aliases", () => {
    same(
      toSubquery(`{ done: Quest(where: { status: { _eq: "Succeeded" } }, limit: 1000) { id } Protocol(where: { id: { _eq: "global" } }) { creators } }`).query,
      `{ done: quests(filter: { status: { equalTo: Succeeded } }, first: 1000) { nodes { id } } Protocol: protocols(filter: { id: { equalTo: "global" } }) { nodes { creators } } }`,
    );
  });

  it("handles _in, _is_null, _gt, several orderings and filters through a relation", () => {
    same(
      toSubquery(`query B($ids: [String!]!, $c: String!) {
        Backing(where: { quest_id: { _in: $ids }, backer_id: { _is_null: false } }, order_by: { amount: desc }, limit: 400) { quest_id backer { id name } }
        Member(where: { creator_id: { _eq: $c } }, order_by: [{ guildXp: desc }, { joinedAt: asc }]) { id }
        Clip(where: { bounty: { creator_id: { _eq: $c } } }) { id }
        XPEvent(where: { delta: { _gt: "0" } }) { delta }
      }`).query,
      `query B($ids: [String!]!, $c: String!) {
        Backing: backings(filter: { questId: { in: $ids }, backerId: { isNull: false } }, orderBy: [AMOUNT_DESC], first: 400) { nodes { quest_id: questId backer { id name } } }
        Member: members(filter: { creatorId: { equalTo: $c } }, orderBy: [GUILD_XP_DESC, JOINED_AT_ASC]) { nodes { id } }
        Clip: clips(filter: { bounty: { creatorId: { equalTo: $c } } }) { nodes { id } }
        XPEvent: xPEvents(filter: { delta: { greaterThan: "0" } }) { nodes { delta } }
      }`,
    );
  });

  it("turns derived arrays into connections", () => {
    same(
      toSubquery(`{ Creator(limit: 2) { id openQuests: quests(where: { status: { _eq: "Open" } }, limit: 1000) { id } moderators(where: { enabled: { _eq: true } }) { account } } }`).query,
      `{ Creator: creators(first: 2) { nodes { id openQuests: quests(filter: { status: { equalTo: Open } }, first: 1000) { nodes { id } } moderators(filter: { enabled: { equalTo: true } }) { nodes { account } } } } }`,
    );
  });

  it("reads the indexing progress from _metadata", () => {
    same(
      toSubquery(`{ chain_metadata { latest_processed_block block_height } }`).query,
      `{ chain_metadata: _metadata { latest_processed_block: lastProcessedHeight block_height: targetHeight } }`,
    );
  });

  it("refuses what it cannot translate", () => {
    expect(() => toSubquery(`{ Nope { id } }`)).toThrow(TranslationError);
    expect(() => toSubquery(`{ Quest(distinct_on: id) { id } }`)).toThrow(TranslationError);
    expect(() => toSubquery(`query Q($w: Quest_bool_exp) { Quest(where: $w) { id } }`)).toThrow(TranslationError);
  });
});

describe("fromSubquery", () => {
  it("unwraps connections at every depth and makes _metadata a one-row list", () => {
    const t = toSubquery(`{ Creator { id quests { id } } chain_metadata { latest_processed_block } }`);
    expect(
      fromSubquery(
        { Creator: { nodes: [{ id: "1", quests: { nodes: [{ id: "3" }] } }] }, chain_metadata: { latest_processed_block: 7 } },
        t,
      ),
    ).toEqual({ Creator: [{ id: "1", quests: [{ id: "3" }] }], chain_metadata: [{ latest_processed_block: 7 }] });
  });
});

describe("the tables above match indexer-stellar/schema.graphql", () => {
  const sdl = readFileSync(new URL("../../../../indexer-stellar/schema.graphql", import.meta.url), "utf8");
  const doc = parse(sdl);
  const types = doc.definitions.filter((d) => d.kind === "ObjectTypeDefinition");
  const enums = new Set(doc.definitions.filter((d) => d.kind === "EnumTypeDefinition").map((d) => (d as { name: { value: string } }).name.value));

  it("lists every entity", () => {
    expect(Object.keys(LIST_FIELDS).sort()).toEqual(types.map((t) => t.name.value).sort());
  });

  it("knows every derived field and every enum-typed field", () => {
    const derived = new Set<string>();
    const enumFields = new Set<string>();
    for (const t of types) {
      for (const f of t.fields ?? []) {
        if (f.directives?.some((d) => d.name.value === "derivedFrom")) derived.add(f.name.value);
        let type = f.type;
        while (type.kind !== "NamedType") type = type.type;
        if (enums.has(type.name.value)) enumFields.add(f.name.value);
      }
    }
    expect([...DERIVED_FIELDS].sort()).toEqual([...derived].sort());
    expect([...ENUM_FIELDS].sort()).toEqual([...enumFields].sort());
  });
});
