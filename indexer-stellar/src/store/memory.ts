// In-memory entity storage behind the same Tx as PgStore, for createTestIndexer().
import { BufferedTx, type Row, type Store, type Tx } from "./tx.js";

export class MemoryStore implements Store {
  private readonly rows = new Map<string, Map<string, Row>>();

  async begin(): Promise<Tx> {
    return new BufferedTx({
      load: async (entity, id) => this.get(entity, id),
      check: () => undefined,
      // the test indexer has no RPC cursor to keep
      apply: async (writes) => {
        for (const w of writes) {
          if (w.row) this.put(w.entity, w.row);
          else this.rows.get(w.entity)?.delete(w.id);
        }
      },
    });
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
