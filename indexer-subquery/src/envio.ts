// "envio" inside the SubQuery bundle: the runtime half of indexer-stellar/src/shim/envio.ts
// (handler registry, contexts, dispatch) without its test indexer, whose MemoryStore reads the
// schema with `fs`, which the SubQuery sandbox does not allow. Types come from the original.
import { ENTITY_NAMES } from "../../indexer-stellar/src/generated/entities.js";
import type {
  EntityOperations,
  EvmOnEventContext,
  Handler,
  IndexedEvent,
  Logger,
  OnEventSpec,
} from "../../indexer-stellar/src/shim/envio.js";
import type { Row, Tx } from "../../indexer-stellar/src/store/tx.js";

export type * from "../../indexer-stellar/src/shim/envio.js";

const handlers = new Map<string, Handler>();
const handlerKey = (contract: string, event: string) => `${contract}.${event}`;

export const indexer = {
  chains: {} as Record<number, Record<string, { addresses: readonly string[] }>>,

  onEvent(spec: OnEventSpec, handler: Handler): void {
    const key = handlerKey(spec.contract, spec.event);
    if (handlers.has(key)) throw new Error(`A handler for ${key} is already registered`);
    handlers.set(key, handler);
  },
};

export function registry(): Map<string, Handler> {
  return new Map(handlers);
}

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

export function makeContext(tx: Tx, log: Logger): EvmOnEventContext {
  const context: Record<string, unknown> = { log };
  for (const name of ENTITY_NAMES) context[name] = entityOperations(tx, name);
  return context as EvmOnEventContext;
}

/** Runs the handler registered for the event, if any. Resolves false when there is none. */
export async function processEvent(tx: Tx, event: IndexedEvent, log: Logger): Promise<boolean> {
  const handler = handlers.get(handlerKey(event.contract, event.event));
  if (!handler) return false;
  const { contract: _contract, event: _event, ...evmEvent } = event;
  await handler({ event: evmEvent, context: makeContext(tx, log) });
  return true;
}
