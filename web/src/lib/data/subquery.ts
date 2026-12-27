/**
 * Runs the indexer queries in this folder, written for Hasura over indexer-stellar, against the
 * SubQuery deployment of the same handlers (indexer-subquery/, hosted on OnFinality). Both index the
 * same entities with the same fields, so a query only needs re-spelling:
 *
 *   Hasura                                   SubQuery (PostGraphile)
 *   Creator(where:, order_by:, limit:)       Creator: creators(filter:, orderBy:, first:) { nodes }
 *   { creator_id: { _eq: $c } }              { creatorId: { equalTo: $c } }
 *   order_by: [{ guildXp: desc }]            orderBy: [GUILD_XP_DESC]
 *   status: { _eq: "Open" }                  status: { equalTo: Open }        (enums are literals)
 *   creator_id                               creator_id: creatorId            (aliased back)
 *   quests(limit: 10) { id }                 quests(first: 10) { nodes { id } }
 *   chain_metadata { latest_processed_block block_height }
 *                                            chain_metadata: _metadata { … lastProcessedHeight … }
 *
 * fromSubquery() then puts the answer back in Hasura's shape (connections → arrays, _metadata → a
 * one-row list), so the mappers do not know which indexer answered.
 */
import {
  Kind,
  parse,
  print,
  type ArgumentNode,
  type DocumentNode,
  type FieldNode,
  type ObjectFieldNode,
  type ObjectValueNode,
  type SelectionNode,
  type SelectionSetNode,
  type ValueNode,
} from "graphql";

/** Hasura root field (the entity name) → SubQuery's list field. */
export const LIST_FIELDS: Readonly<Record<string, string>> = {
  Protocol: "protocols",
  Creator: "creators",
  Moderator: "moderators",
  Player: "players",
  Member: "members",
  PendingXP: "pendingXPs",
  XPEvent: "xPEvents",
  Deposit: "deposits",
  VaultFlow: "vaultFlows",
  Quest: "quests",
  Backing: "backings",
  Battle: "battles",
  Position: "positions",
  JuryCase: "juryCases",
  JuryVote: "juryVotes",
  JuryParams: "juryParams",
  Proposal: "proposals",
  ProposalVote: "proposalVotes",
  Bounty: "bounties",
  BountyFunding: "bountyFundings",
  Clip: "clips",
  ClipVote: "clipVotes",
  Activity: "activities",
};

/** `@derivedFrom` fields (arrays in Hasura, connections in SubQuery). */
export const DERIVED_FIELDS: ReadonlySet<string> = new Set([
  "members",
  "bounties",
  "moderators",
  "deposits",
  "quests",
  "battles",
  "proposals",
  "activities",
  "xpEvents",
  "backings",
  "positions",
  "memberships",
  "votes",
  "clips",
  "fundings",
  "clipVotes",
]);

/** Fields whose type is an enum: a string compared to one becomes an enum literal. */
export const ENUM_FIELDS: ReadonlySet<string> = new Set(["role", "kind", "status", "proposedVerdict", "marketType", "verdict"]);

const OPERATORS: Readonly<Record<string, string>> = {
  _eq: "equalTo",
  _neq: "notEqualTo",
  _in: "in",
  _nin: "notIn",
  _gt: "greaterThan",
  _gte: "greaterThanOrEqualTo",
  _lt: "lessThan",
  _lte: "lessThanOrEqualTo",
  _is_null: "isNull",
  _like: "like",
  _ilike: "likeInsensitive",
};

const LOGICAL: Readonly<Record<string, string>> = { _and: "and", _or: "or", _not: "not" };

export class TranslationError extends Error {}

const name = (value: string) => ({ kind: Kind.NAME, value }) as const;

/** `creator_id` → `creatorId`; other names unchanged. */
const columnName = (field: string) => field.replace(/_id$/, "Id");

/** `guildXp` → `GUILD_XP`, `creator_id` → `CREATOR_ID`, `xp` → `XP`. */
const constantCase = (field: string) =>
  field
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1_$2")
    .toUpperCase();

function enumLiteral(value: ValueNode): ValueNode {
  if (value.kind === Kind.STRING) return { kind: Kind.ENUM, value: value.value };
  if (value.kind === Kind.LIST) return { ...value, values: value.values.map(enumLiteral) };
  return value;
}

function translateOperators(column: string, ops: ObjectValueNode): ObjectValueNode {
  const fields = ops.fields.map((op): ObjectFieldNode => {
    const target = OPERATORS[op.name.value];
    if (!target) throw new TranslationError(`Unsupported operator ${op.name.value} on ${column}`);
    return { ...op, name: name(target), value: ENUM_FIELDS.has(column) ? enumLiteral(op.value) : op.value };
  });
  return { ...ops, fields };
}

/** A Hasura `where` object as a PostGraphile `filter` object. */
function translateWhere(where: ValueNode): ValueNode {
  if (where.kind === Kind.VARIABLE) throw new TranslationError("A `where` passed as a variable cannot be translated");
  if (where.kind === Kind.LIST) return { ...where, values: where.values.map(translateWhere) };
  if (where.kind !== Kind.OBJECT) throw new TranslationError(`Unexpected ${where.kind} in where`);
  const fields = where.fields.map((f): ObjectFieldNode => {
    const key = f.name.value;
    const logical = LOGICAL[key];
    if (logical) return { ...f, name: name(logical), value: translateWhere(f.value) };
    if (f.value.kind !== Kind.OBJECT) throw new TranslationError(`Unexpected ${f.value.kind} for ${key} in where`);
    const isOperators = f.value.fields.every((op) => op.name.value.startsWith("_"));
    return isOperators
      ? { ...f, name: name(columnName(key)), value: translateOperators(key, f.value) }
      : { ...f, name: name(key), value: translateWhere(f.value) }; // a filter through a relation
  });
  return { ...where, fields };
}

/** Hasura `order_by` (an object or a list of objects) as a PostGraphile `orderBy` list. */
function translateOrderBy(orderBy: ValueNode): ValueNode {
  const items = orderBy.kind === Kind.LIST ? orderBy.values : [orderBy];
  const values: ValueNode[] = [];
  for (const item of items) {
    if (item.kind !== Kind.OBJECT) throw new TranslationError(`Unexpected ${item.kind} in order_by`);
    for (const f of item.fields) {
      if (f.value.kind !== Kind.ENUM) throw new TranslationError(`order_by ${f.name.value} must be asc or desc`);
      const direction = f.value.value.startsWith("desc") ? "DESC" : "ASC";
      values.push({ kind: Kind.ENUM, value: `${constantCase(f.name.value)}_${direction}` });
    }
  }
  return { kind: Kind.LIST, values };
}

function translateArguments(args: readonly ArgumentNode[] | undefined): ArgumentNode[] {
  return (args ?? []).map((a) => {
    switch (a.name.value) {
      case "where":
        return { ...a, name: name("filter"), value: translateWhere(a.value) };
      case "order_by":
        return { ...a, name: name("orderBy"), value: translateOrderBy(a.value) };
      case "limit":
        return { ...a, name: name("first") };
      case "offset":
        return a;
      default:
        throw new TranslationError(`Unsupported argument ${a.name.value}`);
    }
  });
}

const selectionSet = (selections: readonly SelectionNode[]): SelectionSetNode => ({ kind: Kind.SELECTION_SET, selections });

/** `field { … }` → `field { nodes { … } }` */
const nodes = (inner: SelectionSetNode): SelectionSetNode =>
  selectionSet([{ kind: Kind.FIELD, name: name("nodes"), selectionSet: inner }]);

function translateEntitySelection(set: SelectionSetNode): SelectionSetNode {
  return selectionSet(
    set.selections.map((s): SelectionNode => {
      if (s.kind !== Kind.FIELD) throw new TranslationError("Fragments are not supported");
      const field = s.name.value;
      if (s.selectionSet) {
        const inner = translateEntitySelection(s.selectionSet);
        if (DERIVED_FIELDS.has(field)) return { ...s, arguments: translateArguments(s.arguments), selectionSet: nodes(inner) };
        if (s.arguments?.length) throw new TranslationError(`Arguments on the relation ${field}`);
        return { ...s, selectionSet: inner };
      }
      if (s.arguments?.length) throw new TranslationError(`Arguments on ${field}`);
      const renamed = columnName(field);
      return renamed === field ? s : { ...s, alias: s.alias ?? name(field), name: name(renamed) };
    }),
  );
}

const METADATA: Readonly<Record<string, string>> = { latest_processed_block: "lastProcessedHeight", block_height: "targetHeight" };

function translateRootField(f: FieldNode): FieldNode {
  const field = f.name.value;
  const alias = f.alias ?? name(field);
  if (field === "chain_metadata") {
    const selections = (f.selectionSet?.selections ?? []).map((s): SelectionNode => {
      if (s.kind !== Kind.FIELD || !METADATA[s.name.value]) throw new TranslationError(`chain_metadata.${s.kind === Kind.FIELD ? s.name.value : "…"} has no SubQuery equivalent`);
      return { ...s, alias: s.alias ?? name(s.name.value), name: name(METADATA[s.name.value]!) };
    });
    return { ...f, alias, name: name("_metadata"), arguments: [], selectionSet: selectionSet(selections) };
  }
  const list = LIST_FIELDS[field];
  if (!list) throw new TranslationError(`Unknown entity ${field}`);
  if (!f.selectionSet) throw new TranslationError(`${field} needs a selection`);
  return { ...f, alias, name: name(list), arguments: translateArguments(f.arguments), selectionSet: nodes(translateEntitySelection(f.selectionSet)) };
}

export type Translated = { readonly query: string; readonly metadataAliases: readonly string[] };

const cache = new Map<string, Translated>();

/** The SubQuery spelling of a Hasura query. Variables carry over unchanged. */
export function toSubquery(hasuraQuery: string): Translated {
  const hit = cache.get(hasuraQuery);
  if (hit) return hit;
  const doc = parse(hasuraQuery);
  const metadataAliases: string[] = [];
  const definitions = doc.definitions.map((d) => {
    if (d.kind !== Kind.OPERATION_DEFINITION || d.operation !== "query") throw new TranslationError("Only queries can be translated");
    const selections = d.selectionSet.selections.map((s) => {
      if (s.kind !== Kind.FIELD) throw new TranslationError("Fragments are not supported");
      if (s.name.value === "chain_metadata") metadataAliases.push((s.alias ?? s.name).value);
      return translateRootField(s);
    });
    return { ...d, selectionSet: selectionSet(selections) };
  });
  const out: Translated = { query: print({ ...doc, definitions } as DocumentNode), metadataAliases };
  if (cache.size > 500) cache.clear();
  cache.set(hasuraQuery, out);
  return out;
}

/** `{ nodes: [...] }` → `[...]`, everywhere in the answer. No entity has a field called `nodes`. */
function flatten(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(flatten);
  if (value !== null && typeof value === "object") {
    const entries = Object.entries(value);
    if (entries.length === 1 && entries[0]![0] === "nodes" && Array.isArray(entries[0]![1])) return flatten(entries[0]![1]);
    return Object.fromEntries(entries.map(([k, v]) => [k, flatten(v)]));
  }
  return value;
}

/** A SubQuery answer in the shape Hasura would have given. */
export function fromSubquery<T>(data: Record<string, unknown>, translated: Translated): T {
  const out = flatten(data) as Record<string, unknown>;
  for (const alias of translated.metadataAliases) {
    const meta = out[alias];
    out[alias] = meta === null || meta === undefined ? [] : [meta];
  }
  return out as T;
}
