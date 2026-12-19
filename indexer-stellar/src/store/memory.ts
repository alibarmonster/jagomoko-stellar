// In-memory entity storage behind the same Tx as PgStore, for createTestIndexer(). Rows are checked
// against schema.graphql the way PgStore and Postgres check them (src/store/validate.ts).
import { readFileSync } from "node:fs";
import { BufferedTx, type Row, type Store, type Tx } from "./tx.js";
import { RowChecker } from "./validate.js";

const SCHEMA = new URL("../../schema.graphql", import.meta.url);
let defaultChecker: RowChecker | undefined;

export class MemoryStore implements Store {
  private readonly rows = new Map<string, Map<string, Row>>();
  private readonly meta = new Map<string, unknown>();
  private readonly checker: RowChecker;

  /** `sdl` defaults to the package's schema.graphql. */
  constructor(sdl?: string) {
    this.checker = sdl === undefined ? (defaultChecker ??= new RowChecker(readFileSync(SCHEMA, "utf8"))) : new RowChecker(sdl);
  }

  async begin(): Promise<Tx> {
    return new BufferedTx({
      load: async (entity, id) => this.get(entity, id),
      check: (entity, row) => this.checker.checkFields(entity, row),
      // the test indexer has no RPC cursor to keep
      apply: async (writes, _cursor, meta) => {
        // like the single SQL transaction in PgStore: one bad row and nothing is written
        for (const w of writes) if (w.row) this.checker.checkNotNull(w.entity, w.row);
        for (const w of writes) {
          if (w.row) this.put(w.entity, w.row);
          else this.rows.get(w.entity)?.delete(w.id);
        }
        for (const [key, value] of meta) this.meta.set(key, structuredClone(value));
      },
    });
  }

  /** A worker key/value committed through Tx.setMeta. */
  getMeta(key: string): unknown {
    const value = this.meta.get(key);
    return value === undefined ? undefined : structuredClone(value);
  }

  get(entity: string, id: string): Row | undefined {
    const row = this.rows.get(entity)?.get(id);
    return row && structuredClone(row);
  }

  getAll(entity: string): Row[] {
    return [...(this.rows.get(entity)?.values() ?? [])].map((r) => structuredClone(r));
  }

  put(entity: string, row: Row): void {
    let table = this.rows.get(entity);
    if (!table) this.rows.set(entity, (table = new Map()));
    table.set(row.id, structuredClone(row));
  }
}
