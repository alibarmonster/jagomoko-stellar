// Schema checks on entity rows, shared by PgStore and the test indexer's MemoryStore so that a
// misspelled or forgotten field fails in tests exactly as it would against Postgres: an unknown
// entity or field when the row is set, a missing non-null field when the batch commits.
import { parseSchema, type Column } from "../schema.js";
import type { Row } from "./tx.js";

export class RowChecker {
  private readonly tables = new Map<string, Map<string, Column>>();

  constructor(sdl: string) {
    for (const e of parseSchema(sdl).entities) this.tables.set(e.name, new Map(e.columns.map((c) => [c.name, c])));
  }

  /** The entity's columns by name; throws for an entity the schema doesn't have. */
  columns(entity: string): Map<string, Column> {
    const t = this.tables.get(entity);
    if (!t) throw new Error(`Unknown entity ${entity}`);
    return t;
  }

  /** At `set`: every key must be a column of the entity. */
  checkFields(entity: string, row: Row): void {
    const t = this.columns(entity);
    for (const key of Object.keys(row)) if (!t.has(key)) throw new Error(`${entity} has no field ${key}`);
  }

  /** At commit: a non-null column left undefined or null (what Postgres' NOT NULL rejects). */
  checkNotNull(entity: string, row: Row): void {
    for (const c of this.columns(entity).values()) {
      if (!c.nullable && (row[c.name] === undefined || row[c.name] === null)) {
        throw new Error(`null value in column "${c.name}" of relation "${entity}" violates not-null constraint`);
      }
    }
  }
}
