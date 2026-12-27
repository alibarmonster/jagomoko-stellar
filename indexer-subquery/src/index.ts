// The SubQuery mapping: one soroban/EventHandler for every indexed contract (project.yaml). Each event
// is decoded and handled exactly as indexer-stellar does it (same decoder, same handlers), with the
// entity writes going to SubQuery's store instead of our Postgres tables.
import "./polyfills.js";
import { Contract, xdr, type rpc } from "@stellar/stellar-sdk";
import type { SorobanEvent } from "@subql/types-stellar";
import "../../indexer-stellar/src/handlers/index.js";
import { decodeEvent, toIndexedEvent } from "../../indexer-stellar/src/rpc/decode.js";
import { BufferedTx } from "../../indexer-stellar/src/store/tx.js";
import { chainConfig, indexedContracts, loadDeployment } from "./deployment.js";
import { indexer, processEvent, type Logger } from "envio";
import { SubqlBackend, type SubqlStore } from "./store.js";

declare const store: SubqlStore;
declare const logger: { info(m: string): void; warn(m: string): void; error(m: string): void; debug(m: string): void };

const deployment = loadDeployment();
const contracts = indexedContracts(deployment);
indexer.chains[0] = chainConfig(deployment);

const log: Logger = {
  debug: (m) => logger.debug(m),
  info: (m) => logger.info(m),
  warn: (m) => logger.warn(m),
  error: (m) => logger.error(m),
};

/**
 * SubQuery's event comes from its own copy of the Stellar SDK; the values are re-read from XDR so the
 * decoder only ever sees objects from ours.
 */
/** Anything that serialises to XDR: an ScVal from either SDK copy. */
type ToXdr = { toXDR(format: "base64"): string };
const ours = (v: ToXdr): xdr.ScVal => xdr.ScVal.fromXDR(v.toXDR("base64"), "base64");

export function toRpcEvent(event: SorobanEvent): rpc.Api.EventResponse {
  const contractId = event.contractId?.toString();
  return {
    id: event.id,
    type: event.type,
    contractId: contractId === undefined ? undefined : new Contract(contractId),
    topic: event.topic.map((t) => ours(t)),
    value: ours(event.value),
    ledger: event.ledger?.sequence ?? Number(BigInt(event.id.split("-")[0]!) >> 32n),
    ledgerClosedAt: event.ledgerClosedAt,
    txHash: event.txHash,
  } as rpc.Api.EventResponse;
}

export async function handleEvent(event: SorobanEvent): Promise<void> {
  const raw = toRpcEvent(event);
  const decoded = decodeEvent(raw, contracts, log);
  if (!decoded) return;
  const tx = new BufferedTx(new SubqlBackend(store));
  await processEvent(tx, toIndexedEvent(raw, decoded), log);
  await tx.commit();
}
