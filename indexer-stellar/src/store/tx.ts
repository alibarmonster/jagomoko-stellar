// A batch of entity writes buffered in memory and applied all at once on commit (with the cursor,
// so a crash can never leave the index ahead of or behind the cursor). Reads see the batch's own
// writes first, then the committed state. Shared by the Postgres store and the test indexer.

export type Row = { readonly id: string } & Record<string, unknown>;

/** How far the RPC event stream has been indexed. */
export type Cursor = { readonly ledger: number; readonly pagingToken: string };

export interface Tx {
  get(entity: string, id: string): Promise<Row | undefined>;
  set(entity: string, row: Row): void;
  delete(entity: string, id: string): void;
  /** Saved together with the writes on commit. */
  setCursor(cursor: Cursor): void;
  commit(): Promise<void>;
  /** Drops the batch. Safe to call on a finished transaction. */
  rollback(): Promise<void>;
}

export interface Store {
  begin(): Promise<Tx>;
}

/** `row` undefined = delete */
export type Write = { readonly entity: string; readonly id: string; readonly row: Row | undefined };

export interface Backend {
  load(entity: string, id: string): Promise<Row | undefined>;
  /** Throws if the row cannot be stored (unknown entity or field). */
  check(entity: string, row: Row): void;
  /** Applies every write and the cursor atomically. */
  apply(writes: readonly Write[], cursor: Cursor | undefined): Promise<void>;
}

const DELETED = Symbol("deleted");

export class BufferedTx implements Tx {
  private readonly writes = new Map<string, Map<string, Row | typeof DELETED>>();
  private cursor: Cursor | undefined;
  private finished = false;

  constructor(private readonly backend: Backend) {}

  async get(entity: string, id: string): Promise<Row | undefined> {
    this.assertOpen();
    const buffered = this.writes.get(entity)?.get(id);
    if (buffered === DELETED) return undefined;
    if (buffered) return structuredClone(buffered);
    return this.backend.load(entity, id);
  }

  set(entity: string, row: Row): void {
    this.assertOpen();
    this.backend.check(entity, row);
    this.bucket(entity).set(row.id, structuredClone(row));
  }

  delete(entity: string, id: string): void {
    this.assertOpen();
    this.bucket(entity).set(id, DELETED);
  }

  setCursor(cursor: Cursor): void {
    this.assertOpen();
    this.cursor = { ...cursor };
  }

  async commit(): Promise<void> {
    this.assertOpen();
    this.finished = true;
    const writes: Write[] = [];
    for (const [entity, rows] of this.writes) {
      for (const [id, row] of rows) writes.push({ entity, id, row: row === DELETED ? undefined : row });
    }
    await this.backend.apply(writes, this.cursor);
  }

  async rollback(): Promise<void> {
    this.finished = true;
    this.writes.clear();
    this.cursor = undefined;
  }

  private bucket(entity: string) {
    let rows = this.writes.get(entity);
    if (!rows) this.writes.set(entity, (rows = new Map()));
    return rows;
  }

  private assertOpen() {
    if (this.finished) throw new Error("Transaction already finished");
  }
}
