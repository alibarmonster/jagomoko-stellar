// The Envio-style reading of schema.graphql shared by the DDL, the Postgres store, the Hasura
// tracker and the entity-type codegen, so all four agree on table and column names.
import {
  Kind,
  parse,
  type ConstDirectiveNode,
  type ConstValueNode,
  type EnumTypeDefinitionNode,
  type FieldDefinitionNode,
  type ObjectTypeDefinitionNode,
  type TypeNode,
} from "graphql";

export type Scalar = "ID" | "String" | "Int" | "BigInt" | "Boolean";
const SCALARS: readonly string[] = ["ID", "String", "Int", "BigInt", "Boolean"];

/** A stored column. Its name is the field name, or `<field>_id` for a relation (as in Envio). */
export type Column = {
  readonly name: string;
  readonly field: string;
  readonly kind: "scalar" | "enum" | "relation" | "list";
  /** the GraphQL type: a scalar, an enum or an entity name (the item type for a list) */
  readonly type: string;
  readonly nullable: boolean;
  readonly indexed: boolean;
  readonly pgType: "text" | "integer" | "numeric" | "boolean" | "jsonb";
};

/** A `@derivedFrom` field: not stored, exposed as an array relationship. */
export type Derived = { readonly name: string; readonly entity: string; readonly field: string };

export type CompositeIndex = readonly { readonly column: string; readonly desc: boolean }[];

export type EntityModel = {
  readonly name: string;
  readonly columns: readonly Column[];
  readonly derived: readonly Derived[];
  readonly compositeIndexes: readonly CompositeIndex[];
};

export type EnumModel = { readonly name: string; readonly values: readonly string[] };

export type SchemaModel = { readonly entities: readonly EntityModel[]; readonly enums: readonly EnumModel[] };

const PG_TYPES: Record<Scalar, Column["pgType"]> = { ID: "text", String: "text", Int: "integer", BigInt: "numeric", Boolean: "boolean" };

type Unwrapped = { name: string; nullable: boolean; list: boolean };

function unwrap(type: TypeNode, where: string): Unwrapped {
  const nullable = type.kind !== Kind.NON_NULL_TYPE;
  const inner = type.kind === Kind.NON_NULL_TYPE ? type.type : type;
  if (inner.kind === Kind.NAMED_TYPE) return { name: inner.name.value, nullable, list: false };
  const item = inner.type.kind === Kind.NON_NULL_TYPE ? inner.type.type : inner.type;
  if (item.kind !== Kind.NAMED_TYPE) throw new Error(`${where}: nested lists are not supported`);
  return { name: item.name.value, nullable, list: true };
}

const directive = (node: { readonly directives?: readonly ConstDirectiveNode[] }, name: string) =>
  node.directives?.find((d) => d.name.value === name);

function stringArg(d: ConstDirectiveNode, arg: string, where: string): string {
  const v = d.arguments?.find((a) => a.name.value === arg)?.value;
  if (v?.kind !== Kind.STRING) throw new Error(`${where}: @${d.name.value}(${arg}:) must be a string`);
  return v.value;
}

export function parseSchema(sdl: string): SchemaModel {
  const doc = parse(sdl);
  const objects = doc.definitions.filter((d): d is ObjectTypeDefinitionNode => d.kind === Kind.OBJECT_TYPE_DEFINITION);
  const enums: EnumModel[] = doc.definitions
    .filter((d): d is EnumTypeDefinitionNode => d.kind === Kind.ENUM_TYPE_DEFINITION)
    .map((d) => ({ name: d.name.value, values: (d.values ?? []).map((v) => v.name.value) }));
  const enumNames = new Set(enums.map((e) => e.name));
  const entityNames = new Set(objects.map((o) => o.name.value));

  const entities = objects.map((obj): EntityModel => {
    const name = obj.name.value;
    const columns: Column[] = [];
    const derived: Derived[] = [];
    for (const f of obj.fields ?? []) {
      const where = `${name}.${f.name.value}`;
      const t = unwrap(f.type, where);
      const from = directive(f, "derivedFrom");
      if (from) {
        if (!t.list || !entityNames.has(t.name)) throw new Error(`${where}: @derivedFrom needs a list of entities`);
        derived.push({ name: f.name.value, entity: t.name, field: stringArg(from, "field", where) });
        continue;
      }
      columns.push(column(f, t, where, enumNames, entityNames));
    }
    const id = columns[0];
    if (id?.name !== "id" || id.type !== "ID" || id.nullable) throw new Error(`${name}: the first field must be "id: ID!"`);
    return { name, columns, derived, compositeIndexes: compositeIndexes(obj, columns) };
  });

  // every @derivedFrom must point at a relation back to its entity
  for (const e of entities) {
    for (const d of e.derived) {
      const target = entities.find((x) => x.name === d.entity)?.columns.find((c) => c.field === d.field);
      if (target?.kind !== "relation" || target.type !== e.name) {
        throw new Error(`${e.name}.${d.name}: @derivedFrom(field: "${d.field}") is not a ${d.entity} relation to ${e.name}`);
      }
    }
  }
  return { entities, enums };
}

function column(f: FieldDefinitionNode, t: Unwrapped, where: string, enums: Set<string>, entities: Set<string>): Column {
  const base = { field: f.name.value, type: t.name, nullable: t.nullable, indexed: directive(f, "index") !== undefined };
  if (t.list) {
    if (!SCALARS.includes(t.name) && !enums.has(t.name)) throw new Error(`${where}: lists of entities need @derivedFrom`);
    return { ...base, name: f.name.value, kind: "list", pgType: "jsonb" };
  }
  if (SCALARS.includes(t.name)) return { ...base, name: f.name.value, kind: "scalar", pgType: PG_TYPES[t.name as Scalar] };
  if (enums.has(t.name)) return { ...base, name: f.name.value, kind: "enum", pgType: "text" };
  if (entities.has(t.name)) return { ...base, name: `${f.name.value}_id`, kind: "relation", pgType: "text" };
  throw new Error(`${where}: unsupported type ${t.name}`);
}

/** `@index(fields: ["creator", ["guildXp", "DESC"]])` on a type; relations index their `_id` column. */
function compositeIndexes(obj: ObjectTypeDefinitionNode, columns: Column[]): CompositeIndex[] {
  const where = obj.name.value;
  return (obj.directives ?? [])
    .filter((d) => d.name.value === "index")
    .map((d) => {
      const fields = d.arguments?.find((a) => a.name.value === "fields")?.value;
      if (fields?.kind !== Kind.LIST) throw new Error(`${where}: @index needs fields: [...]`);
      return fields.values.map((v: ConstValueNode) => {
        const [field, dir] = v.kind === Kind.STRING ? [v.value, "ASC"] : v.kind === Kind.LIST ? v.values.map((x) => (x.kind === Kind.STRING ? x.value : "")) : [];
        const col = columns.find((c) => c.field === field);
        if (!col || (dir !== "ASC" && dir !== "DESC")) throw new Error(`${where}: bad @index field ${JSON.stringify(field)}`);
        return { column: col.name, desc: dir === "DESC" };
      });
    });
}
