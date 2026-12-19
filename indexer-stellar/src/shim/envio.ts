// Stand-in for the parts of the `envio` package (HyperIndex 3.12) that the handlers and tests copied
// from indexer/ use. "envio" resolves here through tsconfig `paths` and the vitest alias.
// Handlers register with indexer.onEvent; the RPC worker (and createTestIndexer) feed decoded
// events to processEvent, which gives each handler a `context` backed by a store transaction.
import { createHash } from "node:crypto";
import { StrKey } from "@stellar/stellar-sdk";
import { ENTITY_NAMES, type Entities } from "../generated/entities.js";
import { MemoryStore } from "../store/memory.js";
import type { Row, Tx } from "../store/tx.js";

export type * from "../generated/entities.js";

export type Address = string;

export type Logger = {
  readonly debug: (message: string, extra?: unknown) => void;
  readonly info: (message: string, extra?: unknown) => void;
  readonly warn: (message: string, extra?: unknown) => void;
  readonly error: (message: string, extra?: unknown) => void;
};

/** Entity operations available in handler contexts (same names and shapes as Envio's). */
export type EntityOperations<Entity> = {
  readonly get: (id: string) => Promise<Entity | undefined>;
  readonly getOrThrow: (id: string, message?: string) => Promise<Entity>;
  readonly getOrCreate: (entity: Entity) => Promise<Entity>;
  readonly set: (entity: Entity) => void;
  readonly deleteUnsafe: (id: string) => void;
};

export type EvmOnEventContext = { readonly log: Logger } & {
  readonly [K in keyof Entities]: EntityOperations<Entities[K]>;
};

/** `number` is the ledger sequence, `timestamp` its close time in seconds; `hash` is the ledger sequence as a string from the RPC worker (getEvents carries no ledger hash). */
export type EventBlock = { readonly number: number; readonly timestamp: number; readonly hash: string };

/** `params` defaults to `any`: handlers read decoded params by name (src/rpc/decode.ts). */
export type EvmEvent<Params = any> = {
  readonly params: Params;
  /** always 0 for Stellar */
  readonly chainId: number;
  /** the contract (C…) that emitted the event */
  readonly srcAddress: string;
  readonly logIndex: number;
  readonly block: EventBlock;
  readonly transaction: { readonly hash: string };
};

/** A decoded event, ready for dispatch. */
export type IndexedEvent = EvmEvent<Readonly<Record<string, unknown>>> & { readonly contract: string; readonly event: string };

export type Handler = (args: { event: EvmEvent; context: EvmOnEventContext }) => Promise<void> | void;

export type OnEventSpec = {
  readonly contract: string;
  readonly event: string;
  /** Envio's field selection; every field is always present here, so it is ignored. */
  readonly fields?: unknown;
};

const handlers = new Map<string, Handler>();
const handlerKey = (contract: string, event: string) => `${contract}.${event}`;

export const indexer = {
  /** Contract addresses per chain id and contract name, filled in by the worker from the deployment. */
  chains: {} as Record<number, Record<string, { addresses: readonly string[] }>>,

  onEvent(spec: OnEventSpec, handler: Handler): void {
    const key = handlerKey(spec.contract, spec.event);
    if (handlers.has(key)) throw new Error(`A handler for ${key} is already registered`);
    handlers.set(key, handler);
  },
};

/** Registered handlers, keyed `Contract.Event`. */
export function registry(): Map<string, Handler> {
  return new Map(handlers);
}

const consoleLog: Logger = {
  debug: (m, extra) => console.debug(m, ...(extra === undefined ? [] : [extra])),
  info: (m, extra) => console.info(m, ...(extra === undefined ? [] : [extra])),
  warn: (m, extra) => console.warn(m, ...(extra === undefined ? [] : [extra])),
  error: (m, extra) => console.error(m, ...(extra === undefined ? [] : [extra])),
};

function entityOperations(tx: Tx, name: string): EntityOperations<Row> {
  const get = (id: string) => tx.get(name, id);
  return {
    get,
    getOrThrow: async (id, message) => {
      const row = await get(id);
      if (!row) throw new Error(message ?? `Entity '${name}' with ID '${id}' is expected to exist.`);
      return row;
    },
    getOrCreate: async (entity) => {
      const row = await get(entity.id);
      if (row) return row;
      tx.set(name, entity);
      return entity;
    },
    set: (entity) => tx.set(name, entity),
    deleteUnsafe: (id) => tx.delete(name, id),
  };
}

/** A handler `context` whose entity reads and writes go through `tx`. */
export function makeContext(tx: Tx, log: Logger = consoleLog): EvmOnEventContext {
  const context: Record<string, unknown> = { log };
  for (const name of ENTITY_NAMES) context[name] = entityOperations(tx, name);
  return context as EvmOnEventContext;
}

/** Runs the handler registered for the event, if any. Resolves false when there is none. */
export async function processEvent(tx: Tx, event: IndexedEvent, log: Logger = consoleLog): Promise<boolean> {
  const handler = handlers.get(handlerKey(event.contract, event.event));
  if (!handler) return false;
  const { contract: _contract, event: _event, ...evmEvent } = event;
  await handler({ event: evmEvent, context: makeContext(tx, log) });
  return true;
}

// ---------------------------------------------------------------------------------------------
// test indexer

export const TestHelpers = {
  Addresses: {
    /** Valid Stellar account addresses (G…), deterministic. */
    mockAddresses: [
      "GAAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQDZ7H",
      "GABAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEJXA",
      "GABQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQHGPC",
      "GACAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAJJHP",
      "GACQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKG7N",
      "GADAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDANWXK",
      "GADQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOZPI",
      "GAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEARIHQ",
      "GAEQSCIJBEEQSCIJBEEQSCIJBEEQSCIJBEEQSCIJBEEQSCIJBEEQSH7S",
      "GAFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAVXXV",
      "GAFQWCYLBMFQWCYLBMFQWCYLBMFQWCYLBMFQWCYLBMFQWCYLBMFQWYPX",
      "GAGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYXH2",
      "GAGQ2DINBUGQ2DINBUGQ2DINBUGQ2DINBUGQ2DINBUGQ2DINBUGQ3Y7Y",
      "GAHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4IX7",
      "GAHQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ7HP5",
      "GAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBBKGO",
      "GAIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCF6M",
      "GAJBEEQSCIJBEEQSCIJBEEQSCIJBEEQSCIJBEEQSCIJBEEQSCIJBFVWL",
      "GAJRGEYTCMJRGEYTCMJRGEYTCMJRGEYTCMJRGEYTCMJRGEYTCMJRG2OJ",
      "GAKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIVGE",
    ],
    defaultAddress: "GAAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQDZ7H",
  },
} as const;

export type SimulateItem = {
  readonly contract: string;
  readonly event: string;
  readonly params?: Readonly<Record<string, unknown>>;
  /** default: the contract's first address in indexer.chains, else a fixed C… address per contract name */
  readonly srcAddress?: string;
  /** default: counts up across the indexer's events */
  readonly logIndex?: number;
  /** default: the previous event's ledger and timestamp (0 for the first); hash derived from the number */
  readonly block?: Partial<EventBlock>;
  /** default: derived from the block number, so events in one block share a transaction */
  readonly transaction?: { readonly hash?: string };
};

export type TestIndexerEntityOperations<Entity> = {
  readonly get: (id: string) => Promise<Entity | undefined>;
  readonly getOrThrow: (id: string, message?: string) => Promise<Entity>;
  readonly getAll: () => Promise<Entity[]>;
  readonly set: (entity: Entity) => void;
};

export type TestIndexer = {
  /** Runs the simulated events in order in one batch; rejects (writing nothing) if a handler throws. */
  readonly process: (args: { chains: Record<number, { simulate?: readonly SimulateItem[] }> }) => Promise<void>;
} & { readonly [K in keyof Entities]: TestIndexerEntityOperations<Entities[K]> };

const sha256 = (s: string) => createHash("sha256").update(s).digest();

function defaultSrcAddress(chainId: number, contract: string): string {
  return indexer.chains[chainId]?.[contract]?.addresses[0] ?? StrKey.encodeContract(sha256(`contract:${contract}`));
}

export function createTestIndexer(): TestIndexer {
  const store = new MemoryStore();
  let nextLogIndex = 0;
  let last = { number: 0, timestamp: 0 };

  async function process({ chains }: { chains: Record<number, { simulate?: readonly SimulateItem[] }> }) {
    const tx = await store.begin();
    try {
      for (const [chainKey, chain] of Object.entries(chains)) {
        const chainId = Number(chainKey);
        for (const item of chain.simulate ?? []) {
          last = { number: item.block?.number ?? last.number, timestamp: item.block?.timestamp ?? last.timestamp };
          const event: IndexedEvent = {
            contract: item.contract,
            event: item.event,
            params: item.params ?? {},
            chainId,
            srcAddress: item.srcAddress ?? defaultSrcAddress(chainId, item.contract),
            logIndex: item.logIndex ?? nextLogIndex++,
            block: { ...last, hash: item.block?.hash ?? sha256(`ledger:${last.number}`).toString("hex") },
            transaction: { hash: item.transaction?.hash ?? sha256(`tx:${last.number}`).toString("hex") },
          };
          if (!(await processEvent(tx, event))) throw new Error(`No handler registered for ${item.contract}.${item.event}`);
        }
      }
      await tx.commit();
    } catch (err) {
      await tx.rollback();
      throw err;
    }
  }

  const out: Record<string, unknown> = { process };
  for (const name of ENTITY_NAMES) {
    const ops: TestIndexerEntityOperations<Row> = {
      get: async (id) => store.get(name, id),
      getOrThrow: async (id, message) => {
        const row = store.get(name, id);
        if (!row) throw new Error(message ?? `Entity '${name}' with ID '${id}' is expected to exist.`);
        return row;
      },
      getAll: async () => store.getAll(name),
      set: (entity) => store.put(name, entity),
    };
    out[name] = ops;
  }
  return out as TestIndexer;
}
