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
  /** A worker key/value (the `_meta` table), saved together with the writes on commit. */
  setMeta(key: string, value: unknown): void;
  /** Marks the batch as it is now; rollbackTo(mark) drops everything buffered after it. */
  savepoint(): Savepoint;
  rollbackTo(savepoint: Savepoint): void;
  commit(): Promise<void>;
  /** Drops the batch. Safe to call on a finished transaction. */
  rollback(): Promise<void>;
}

/** Opaque: what savepoint() hands out. */
export type Savepoint = { readonly __savepoint: unique symbol };

export interface Store {
  begin(): Promise<Tx>;
}

/** `row` undefined = delete */
export type Write = { readonly entity: string; readonly id: string; readonly row: Row | undefined };

export interface Backend {
  load(entity: string, id: string): Promise<Row | undefined>;
  /** Throws if the row cannot be stored (unknown entity or field). */
  check(entity: string, row: Row): void;
  /** Applies every write, the cursor and the meta values atomically. */
  apply(writes: readonly Write[], cursor: Cursor | undefined, meta: ReadonlyMap<string, unknown>): Promise<void>;
}

const DELETED = Symbol("deleted");

type Buffer = Map<string, Map<string, Row | typeof DELETED>>;
type Mark = { readonly writes: Buffer; readonly cursor: Cursor | undefined; readonly meta: Map<string, unknown> };

export class BufferedTx implements Tx {
  private writes: Buffer = new Map();
  private cursor: Cursor | undefined;
  private meta = new Map<string, unknown>();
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

  setMeta(key: string, value: unknown): void {
    this.assertOpen();
    this.meta.set(key, structuredClone(value));
  }

  savepoint(): Savepoint {
    this.assertOpen();
    // buffered rows are never mutated in place (set stores a clone, get hands out one), so copying
    // the maps is enough
    const mark: Mark = { writes: copyBuffer(this.writes), cursor: this.cursor, meta: new Map(this.meta) };
    return mark as unknown as Savepoint;
  }

  rollbackTo(savepoint: Savepoint): void {
    this.assertOpen();
    const mark = savepoint as unknown as Mark;
    this.writes = copyBuffer(mark.writes);
    this.cursor = mark.cursor;
    this.meta = new Map(mark.meta);
  }

  async commit(): Promise<void> {
    this.assertOpen();
    this.finished = true;
    const writes: Write[] = [];
    for (const [entity, rows] of this.writes) {
      for (const [id, row] of rows) writes.push({ entity, id, row: row === DELETED ? undefined : row });
    }
    await this.backend.apply(writes, this.cursor, this.meta);
  }

  async rollback(): Promise<void> {
    this.finished = true;
    this.writes.clear();
    this.cursor = undefined;
    this.meta.clear();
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

function copyBuffer(writes: Buffer): Buffer {
  return new Map([...writes].map(([entity, rows]) => [entity, new Map(rows)]));
}
