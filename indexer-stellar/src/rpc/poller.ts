// Follows the indexed contracts' events through Stellar RPC getEvents and feeds them to the handlers.
//
// - Resumes after the stored cursor, else at startLedger.
// - Each page is one store transaction: every handler's writes plus the new cursor commit together,
//   or (if a handler throws) nothing does and runOnce rejects, so the next run retries the same page.
// - RPC keeps about 7 days of events. If the resume point has already left retention (getHealth's
//   oldestLedger, or getEvents refusing the start), the missed range is logged as
//   "INDEXER GAP: ledgers X..Y are outside RPC retention", recorded in _meta.gap, and indexing
//   carries on from oldestLedger. A snapshot (src/snapshot.ts) is what fills such a gap.
// - Once a gap is recorded, later events may refer to entities created inside it (or debit balances
//   it would have credited), so their handlers can throw for no fault of their own. From then on
//   each event runs inside a savepoint: if its handler throws, its writes are rolled back, the event
//   is logged as "INDEXER SKIP: <Contract>.<Event> <id>: <message>" and appended to _meta.skipped
//   (the last SKIPPED_CAP of them, plus a running count), and the page carries on. Without a gap a
//   throwing handler is a real bug, and the page is retried as above.
import type { rpc } from "@stellar/stellar-sdk";
import { processEvent, type IndexedEvent, type Logger } from "../shim/envio.js";
import type { Cursor, Tx } from "../store/tx.js";
import { decodeEvent, toIndexedEvent } from "./decode.js";

export interface PollerRpc {
  getHealth(): Promise<{ latestLedger: number; oldestLedger: number }>;
  getEvents(request: rpc.Api.GetEventsRequest): Promise<{ events: rpc.Api.EventResponse[]; cursor: string; latestLedger: number }>;
}

/** What the poller needs from PgStore. */
export interface PollerStore {
  begin(): Promise<Tx>;
  cursor(): Promise<Cursor | undefined>;
  setChainHead(head: { startBlock: number; blockHeight: number }): Promise<void>;
  getMeta(key: string): Promise<unknown>;
  setMeta(key: string, value: unknown): Promise<void>;
}

/** Runs the handler for an event; false when none is registered (the event is skipped). */
export type Dispatch = (tx: Tx, event: IndexedEvent) => Promise<boolean>;

export type RunOptions = {
  readonly rpc: PollerRpc;
  readonly store: PollerStore;
  /** C… id → contract name; nothing else is requested or decoded */
  readonly contracts: Readonly<Record<string, string>>;
  /** where to begin when there is no stored cursor */
  readonly startLedger: number;
  /** events per getEvents page (default 1000, the RPC maximum) */
  readonly limit?: number;
  /** pages per run at most (default 100), so a long catch-up still returns now and then */
  readonly maxPages?: number;
  readonly log?: Pick<Logger, "info" | "warn">;
  /** default: the shim's processEvent (handlers registered with indexer.onEvent) */
  readonly dispatch?: Dispatch;
};

export type Gap = { readonly from: number; readonly to: number };

/** _meta.skipped: events whose handler threw after a gap, the most recent SKIPPED_CAP of them. */
export type Skipped = {
  readonly count: number;
  readonly events: readonly { readonly id: string; readonly contract: string; readonly event: string; readonly error: string }[];
};

export const SKIPPED_CAP = 200;

const MAX_IDS_PER_FILTER = 5;
const MAX_FILTERS = 5;

/** getEvents filters for the contracts: at most 5 ids per filter and 5 filters per request. */
export function buildFilters(contractIds: readonly string[]): rpc.Api.EventFilter[] {
  if (contractIds.length === 0) throw new Error("No contracts to index");
  if (contractIds.length > MAX_IDS_PER_FILTER * MAX_FILTERS) {
    // More would need several requests, each with its own cursor; not needed for 8 contracts.
    throw new Error(`At most ${MAX_IDS_PER_FILTER * MAX_FILTERS} contracts fit in one getEvents request, got ${contractIds.length}`);
  }
  const filters: rpc.Api.EventFilter[] = [];
  for (let i = 0; i < contractIds.length; i += MAX_IDS_PER_FILTER) {
    filters.push({ type: "contract", contractIds: contractIds.slice(i, i + MAX_IDS_PER_FILTER) });
  }
  return filters;
}

/** The ledger a getEvents cursor (`<TOID>-<event index>`, TOID = ledger << 32 | …) points into. */
export function cursorLedger(cursor: string): number {
  const m = /^(\d+)-\d+$/.exec(cursor);
  if (!m) throw new Error(`Unexpected getEvents cursor ${cursor}`);
  return Number(BigInt(m[1]!) >> 32n);
}

const byId = (a: rpc.Api.EventResponse, b: rpc.Api.EventResponse) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);

/** Indexes everything new, page by page, until caught up with the RPC (or maxPages). */
export async function runOnce(opts: RunOptions): Promise<{ processed: number; cursor: string }> {
  const limit = opts.limit ?? 1_000;
  const maxPages = opts.maxPages ?? 100;
  const log = opts.log ?? console;
  const dispatch = opts.dispatch ?? ((tx, event) => processEvent(tx, event));
  const { store } = opts;
  const filters = buildFilters(Object.keys(opts.contracts));

  const stored = await store.cursor();
  /** the last ledger fully indexed */
  let done = stored?.ledger ?? opts.startLedger - 1;
  /** undefined: start the next request at ledger done + 1 instead of after a cursor */
  let token = stored?.pagingToken;
  /** a gap is on record: skip events whose handler throws instead of retrying the page */
  let afterGap = (await store.getMeta("gap")) !== undefined;

  /**
   * Keeps the next request inside RPC retention: if ledgers not yet indexed are gone, records the
   * gap and moves past it; if only the cursor's own ledger is gone (resuming right at the edge),
   * restarts by ledger instead. True when anything changed.
   */
  const keepInRetention = async (oldestLedger: number): Promise<boolean> => {
    if (done + 1 < oldestLedger) {
      const gap = { from: done + 1, to: oldestLedger - 1 };
      log.warn(`INDEXER GAP: ledgers ${gap.from}..${gap.to} are outside RPC retention`);
      const prev = (await store.getMeta("gap")) as Gap | undefined;
      await store.setMeta("gap", prev ? { from: Math.min(prev.from, gap.from), to: Math.max(prev.to, gap.to) } : gap);
      done = oldestLedger - 1;
      token = undefined;
      afterGap = true;
      return true;
    }
    if (token !== undefined && cursorLedger(token) < oldestLedger) {
      token = undefined;
      return true;
    }
    return false;
  };

  const health = await opts.rpc.getHealth();
  let latest = health.latestLedger;
  await keepInRetention(health.oldestLedger);

  const fetchPage = async () => {
    for (let attempt = 0; ; attempt++) {
      const request: rpc.Api.GetEventsRequest =
        token !== undefined ? { filters, cursor: token, limit } : { filters, startLedger: done + 1, limit };
      try {
        return await opts.rpc.getEvents(request);
      } catch (err) {
        // Retention may have moved past the start since getHealth ("startLedger must be between the
        // oldest ledger …"): check again, and retry from the new oldest ledger if so.
        if (attempt >= 2 || !(await keepInRetention((await opts.rpc.getHealth()).oldestLedger))) throw err;
      }
    }
  };

  let processed = 0;
  for (let page = 0; page < maxPages; page++) {
    const res = await fetchPage();
    latest = res.latestLedger;
    const events = [...res.events].sort(byId);
    const full = res.events.length >= limit;
    // A full page may stop in the middle of a ledger; otherwise the RPC scanned through the ledger
    // its cursor points into (stellar-rpc returns the end of the scanned window).
    const reached = Math.max(done, full ? events.at(-1)!.ledger - 1 : cursorLedger(res.cursor));
    const progressed = res.cursor !== token;

    const tx = await store.begin();
    try {
      let skipped: Skipped | undefined;
      for (const raw of events) {
        const decoded = decodeEvent(raw, opts.contracts, log);
        if (!decoded) continue;
        const event = toIndexedEvent(raw, decoded);
        if (!afterGap) {
          if (await dispatch(tx, event)) processed++;
          continue;
        }
        const mark = tx.savepoint();
        try {
          if (await dispatch(tx, event)) processed++;
        } catch (err) {
          tx.rollbackTo(mark);
          const error = err instanceof Error ? err.message : String(err);
          log.warn(`INDEXER SKIP: ${event.contract}.${event.event} ${raw.id}: ${error}`);
          skipped ??= ((await store.getMeta("skipped")) as Skipped | undefined) ?? { count: 0, events: [] };
          skipped = {
            count: skipped.count + 1,
            events: [...skipped.events, { id: raw.id, contract: event.contract, event: event.event, error }].slice(-SKIPPED_CAP),
          };
          tx.setMeta("skipped", skipped);
        }
      }
      if (progressed) tx.setCursor({ ledger: reached, pagingToken: res.cursor });
      await tx.commit();
    } catch (err) {
      await tx.rollback();
      throw err;
    }
    done = reached;
    token = res.cursor;
    if (!progressed || (!full && done >= res.latestLedger)) break;
  }

  await store.setChainHead({ startBlock: opts.startLedger, blockHeight: latest });
  return { processed, cursor: token ?? "" };
}
