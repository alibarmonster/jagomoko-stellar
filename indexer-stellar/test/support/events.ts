// getEvents fixtures shaped like the SDK's parsed responses: every ScVal goes through base64 XDR and
// back, and contractId is a Contract, exactly as rpc.Server.getEvents hands them out.
import { Address, Contract, nativeToScVal, xdr, type rpc } from "@stellar/stellar-sdk";
import deployment from "../../deployment.json" with { type: "json" };

export const CONTRACT_IDS = deployment.contracts;

/** C… id → contract name, for the indexed contracts used in the tests */
export const CONTRACTS: Record<string, string> = Object.fromEntries(
  (["CreatorRegistry", "Character", "SplitVault", "Jury", "QuestEscrow", "PredictionBattle", "CommunityTreasury", "ClipBoard"] as const).map(
    (name) => [CONTRACT_IDS[name], name],
  ),
);

export const ALICE = "GB4Z3TD5HGHVVSVHOYUIBBLAW2I56657A74PLZSOZ5ZTE24BZQCYF6EV";
export const BOB = "GAAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQDZ7H";

export const sym = (s: string) => xdr.ScVal.scvSymbol(s);
export const u32 = (n: number) => nativeToScVal(n, { type: "u32" });
export const u64 = (n: bigint | number) => nativeToScVal(BigInt(n), { type: "u64" });
export const i64 = (n: bigint | number) => nativeToScVal(BigInt(n), { type: "i64" });
export const i128 = (n: bigint | number) => nativeToScVal(BigInt(n), { type: "i128" });
export const str = (s: string) => nativeToScVal(s, { type: "string" });
export const bool = (b: boolean) => nativeToScVal(b);
export const addr = (a: string) => new Address(a).toScVal();
export const vec = (items: xdr.ScVal[]) => xdr.ScVal.scvVec(items);
export const none = () => xdr.ScVal.scvVoid();

/** A `#[contractevent]` data map: Symbol keys, sorted as the host sorts them. */
export const map = (fields: Record<string, xdr.ScVal>) =>
  xdr.ScVal.scvMap(
    Object.keys(fields)
      .sort()
      .map((k) => new xdr.ScMapEntry({ key: sym(k), val: fields[k]! })),
  );

/** A getEvents id: 19-digit TOID (ledger << 32 | tx << 12 | op), "-", 10-digit event index. */
export function eventId(ledger: number, tx = 1, op = 0, index = 0): string {
  const toid = (BigInt(ledger) << 32n) | (BigInt(tx) << 12n) | BigInt(op);
  return `${toid.toString().padStart(19, "0")}-${index.toString().padStart(10, "0")}`;
}

const roundtrip = (v: xdr.ScVal) => xdr.ScVal.fromXdr(v.toXdr("base64"), "base64");

export type Fixture = {
  readonly contract: string;
  readonly topics: readonly xdr.ScVal[];
  readonly data: xdr.ScVal;
  readonly ledger: number;
  readonly tx?: number;
  readonly index?: number;
  readonly closedAt?: string;
  readonly txHash?: string;
};

export function rawEvent(f: Fixture): rpc.Api.EventResponse {
  return {
    id: eventId(f.ledger, f.tx ?? 1, 0, f.index ?? 0),
    type: "contract",
    ledger: f.ledger,
    ledgerClosedAt: f.closedAt ?? "2026-12-18T10:00:00Z",
    transactionIndex: f.tx ?? 1,
    operationIndex: 0,
    txHash: f.txHash ?? `${f.ledger.toString(16).padStart(8, "0")}${"ab".repeat(28)}`,
    contractId: new Contract(f.contract),
    topic: f.topics.map(roundtrip),
    value: roundtrip(f.data),
  };
}

/** SplitVault `Deposited`: topics (creator_id, from), the rest in the data map. */
export function deposited(ledger: number, opts: { creatorId?: bigint; amount?: bigint; memo?: string; tx?: number; index?: number } = {}) {
  return rawEvent({
    contract: CONTRACT_IDS.SplitVault,
    ledger,
    tx: opts.tx,
    index: opts.index,
    topics: [sym("deposited"), u64(opts.creatorId ?? 7n), addr(ALICE)],
    data: map({
      asset: addr(CONTRACT_IDS.MockUSDC),
      amount: i128(opts.amount ?? 5_000_000n),
      usd_value: i128(opts.amount ?? 5_000_000n),
      creator_cut: i128(4_000_000n),
      treasury_cut: i128(750_000n),
      community_cut: i128(250_000n),
      memo: str(opts.memo ?? "gg"),
    }),
  });
}
