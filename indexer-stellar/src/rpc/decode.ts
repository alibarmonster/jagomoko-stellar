// Turns a getEvents result into the `Contract.Event` + params the handlers expect.
// Only contracts listed in `contracts` (C… id → name) are decoded: an event from any other contract,
// even one with a familiar topic, is dropped. Params follow the Envio conventions the handlers were
// written for: camelCase names, every integer a bigint (u32 enums such as Verdict, Role and XpKind
// included; the contracts emit them as u32 with the Solidity enum values), addresses as G…/C…
// strings, Option None as undefined, Vec as arrays, Bytes as hex.
import { scValToNative, type rpc, type xdr } from "@stellar/stellar-sdk";
import type { IndexedEvent, Logger } from "../shim/envio.js";
import { EVENT_TABLE } from "./events.js";

export type DecodedEvent = { readonly contract: string; readonly event: string; readonly params: Record<string, unknown> };

const consoleWarn: Pick<Logger, "warn"> = { warn: (m) => console.warn(m) };

/** null when the contract is not indexed or the event is not one of its known events. */
export function decodeEvent(
  raw: rpc.Api.EventResponse,
  contracts: Readonly<Record<string, string>>,
  log: Pick<Logger, "warn"> = consoleWarn,
): DecodedEvent | null {
  const contractId = raw.contractId?.contractId();
  const contract = contractId === undefined ? undefined : contracts[contractId];
  const events = contract === undefined ? undefined : EVENT_TABLE[contract];
  if (contract === undefined || events === undefined) return null;

  const [head, ...topics] = raw.topic;
  const symbol = head?.type === "scvSymbol" ? head.sym.toString() : undefined;
  const spec = symbol === undefined ? undefined : events[symbol];
  if (spec === undefined) {
    log.warn(`Skipping unknown event ${symbol ?? "(no symbol topic)"} from ${contract} (${contractId}) in ${raw.id}`);
    return null;
  }

  const name = `${contract}.${spec.event}`;
  if (topics.length !== spec.topics.length) {
    throw new Error(`${name} in ${raw.id}: expected ${spec.topics.length} topics after the name, got ${topics.length}`);
  }
  if (raw.value.type !== "scvMap") throw new Error(`${name} in ${raw.id}: expected a map as data, got ${raw.value.type}`);

  const params: Record<string, unknown> = {};
  spec.topics.forEach((field, i) => (params[camelCase(field)] = scValToParam(topics[i]!)));
  // The map is sparse (a None field is left out), so declared fields start as undefined.
  for (const field of spec.data) params[camelCase(field)] = undefined;
  Object.assign(params, scValToParam(raw.value));
  return { contract, event: spec.event, params };
}

/** Converts one ScVal; integers of every width become bigint, map keys become camelCase. */
export function scValToParam(v: xdr.ScVal): unknown {
  switch (v.type) {
    case "scvVoid":
      return undefined;
    case "scvBool":
      return v.b;
    case "scvU32":
      return BigInt(v.u32);
    case "scvI32":
      return BigInt(v.i32);
    case "scvU64":
    case "scvI64":
    case "scvU128":
    case "scvI128":
    case "scvU256":
    case "scvI256":
    case "scvTimepoint":
    case "scvDuration":
      return BigInt(scValToNative(v) as bigint);
    case "scvString":
      return v.str.toString();
    case "scvSymbol":
      return v.sym.toString();
    case "scvBytes":
      return Buffer.from(v.bytes.toBytes()).toString("hex");
    case "scvAddress":
      return scValToNative(v) as string;
    case "scvVec":
      return (v.vec ?? []).map(scValToParam);
    case "scvMap": {
      const out: Record<string, unknown> = {};
      for (const entry of v.map ?? []) {
        const key = scValToParam(entry.key);
        if (typeof key !== "string") throw new Error(`Unsupported map key ${entry.key.type}`);
        out[camelCase(key)] = scValToParam(entry.val);
      }
      return out;
    }
    default:
      throw new Error(`Unsupported ScVal ${v.type}`);
  }
}

export const camelCase = (s: string) => s.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase());

/**
 * A getEvents id is `<TOID>-<event index>`, the TOID being ledger << 32 | tx order << 12 | op index.
 * logIndex keeps the in-ledger part, `(TOID mod 2^32) * 10^6 + event index`, so it sorts like the id
 * within a ledger and `${block.number}-${logIndex}` (the handlers' eventId) is unique. Max ≈ 4.3e15,
 * a safe integer.
 */
export function logIndexOf(id: string): number {
  const m = /^(\d+)-(\d+)$/.exec(id);
  if (!m) throw new Error(`Unexpected event id ${id}`);
  const index = Number(m[2]);
  if (index >= 1_000_000) throw new Error(`Event index too large in ${id}`);
  return Number(BigInt(m[1]!) & 0xffff_ffffn) * 1_000_000 + index;
}

/**
 * Envio's event shape. block.hash is the ledger sequence as a string (getEvents carries no ledger
 * hash; no handler reads it), block.timestamp is ledgerClosedAt in unix seconds, chainId is 0.
 */
export function toIndexedEvent(raw: rpc.Api.EventResponse, decoded: DecodedEvent): IndexedEvent {
  return {
    contract: decoded.contract,
    event: decoded.event,
    params: decoded.params,
    chainId: 0,
    srcAddress: raw.contractId!.contractId(),
    logIndex: logIndexOf(raw.id),
    block: { number: raw.ledger, timestamp: Math.floor(Date.parse(raw.ledgerClosedAt) / 1000), hash: String(raw.ledger) },
    transaction: { hash: raw.txHash },
  };
}
