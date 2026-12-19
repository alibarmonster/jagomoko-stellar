import { afterEach, describe, expect, it, vi } from "vitest";
import { Address, nativeToScVal, rpc, scValToNative, StrKey, xdr, type Transaction } from "@stellar/stellar-sdk";
import { CONTRACTS, NETWORK_PASSPHRASE, ZERO_ADDRESS } from "./config";
import { isHandleTaken, quoteXlm, readContract, readViewer } from "./reads";

const VIEWER = StrKey.encodeEd25519PublicKey(Buffer.alloc(32, 200));

type Invocation = { contract: string; method: string; args: unknown[]; source: string; passphrase: string };

/** Answers simulations from a table (contract.method -> result) and records what was asked. No network. */
function fakeRpc(answer: (i: Invocation) => xdr.ScVal | { error: string }) {
  const seen: Invocation[] = [];
  const spy = vi.spyOn(rpc.Server.prototype, "simulateTransaction").mockImplementation(async (tx) => {
    const t = tx as Transaction;
    const op = t.operations[0] as unknown as { func: xdr.HostFunction };
    if (op.func.type !== "hostFunctionTypeInvokeContract") throw new Error(`not a contract call: ${op.func.type}`);
    const call = op.func.invokeContract;
    const i: Invocation = {
      contract: Address.fromScAddress(call.contractAddress).toString(),
      method: call.functionName.toString(),
      args: call.args.map((a) => scValToNative(a) as unknown),
      source: t.source,
      passphrase: t.networkPassphrase,
    };
    seen.push(i);
    const out = answer(i);
    if ("error" in out) return { id: "1", latestLedger: 1, events: [], error: out.error, _parsed: true } as never;
    return { id: "1", latestLedger: 1, events: [], _parsed: true, minResourceFee: "0", result: { auth: [], retval: out } } as never;
  });
  return { seen, spy };
}

afterEach(() => vi.restoreAllMocks());

describe("readContract", () => {
  it("simulates one invocation from a dummy account, on testnet, and decodes the result", async () => {
    const { seen } = fakeRpc(() => nativeToScVal(42n, { type: "u64" }));
    const value = await readContract<bigint>(CONTRACTS.registry, "creator_count", []);
    expect(value).toBe(42n);
    expect(seen).toEqual([{ contract: CONTRACTS.registry, method: "creator_count", args: [], source: ZERO_ADDRESS, passphrase: NETWORK_PASSPHRASE }]);
  });

  it("throws the simulation's error, tagged with the contract it was sent to", async () => {
    fakeRpc(() => ({ error: "HostError: Error(Contract, #10)" }));
    const failure = await readContract(CONTRACTS.practiceFaucet, "claim", []).catch((e: unknown) => e);
    expect(failure).toBeInstanceOf(Error);
    expect((failure as Error).message).toMatch(/Error\(Contract, #10\)/);
    expect((failure as { contractId?: string }).contractId).toBe(CONTRACTS.practiceFaucet);
  });
});

describe("isHandleTaken", () => {
  it("asks the registry for the handle's id (0 = free)", async () => {
    const { seen } = fakeRpc((i) => nativeToScVal(i.args[0] === "neonblade" ? 1n : 0n, { type: "u64" }));
    expect(await isHandleTaken("neonblade")).toBe(true);
    expect(await isHandleTaken("nobody")).toBe(false);
    expect(seen.map((i) => [i.contract, i.method, i.args])).toEqual([
      [CONTRACTS.registry, "id_of_handle", ["neonblade"]],
      [CONTRACTS.registry, "id_of_handle", ["nobody"]],
    ]);
  });
});

describe("quoteXlm", () => {
  it("asks the vault what an XLM amount is worth in USD (6 decimals)", async () => {
    const { seen } = fakeRpc(() => nativeToScVal(1_500_000n, { type: "i128" }));
    expect(await quoteXlm(125_000_000n)).toBe(1_500_000n);
    expect(seen[0]).toMatchObject({ contract: CONTRACTS.vault, method: "quote_xlm", args: [125_000_000n] });
  });
});

describe("readViewer", () => {
  const profile = xdr.ScVal.scvMap([
    new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("name"), val: nativeToScVal("Knight-dkzk", { type: "string" }) }),
    new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("role"), val: nativeToScVal(2, { type: "u32" }) }),
    new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("xp"), val: nativeToScVal(1_600n, { type: "u64" }) }),
  ]);

  it("reads balance, character, jury status and the guild this account owns", async () => {
    fakeRpc((i) => {
      const key = `${i.contract === CONTRACTS.usd ? "usd" : i.contract === CONTRACTS.character ? "character" : i.contract === CONTRACTS.jury ? "jury" : "registry"}.${i.method}`;
      switch (key) {
        case "usd.balance":
          return nativeToScVal(7_000_000n, { type: "i128" });
        case "character.has_character":
        case "jury.is_enlisted":
          return xdr.ScVal.scvBool(true);
        case "registry.id_of_owner":
          return nativeToScVal(3n, { type: "u64" });
        case "registry.handle_of":
          return nativeToScVal("neonblade", { type: "string" });
        case "character.profile_of":
          return profile;
        default:
          return { error: `unexpected ${key}` };
      }
    });
    expect(await readViewer(VIEWER)).toEqual({
      balance: 7_000_000n,
      enlisted: true,
      realm: { creatorId: 3n, handle: "neonblade" },
      character: { role: "Judge", name: "Knight-dkzk", xp: 1_600n },
    });
  });

  it("a new account: no character, no guild", async () => {
    const { seen } = fakeRpc((i) => {
      if (i.method === "balance") return nativeToScVal(0n, { type: "i128" });
      if (i.method === "id_of_owner") return nativeToScVal(0n, { type: "u64" });
      return xdr.ScVal.scvBool(false);
    });
    expect(await readViewer(VIEWER)).toEqual({ balance: 0n, character: null, enlisted: false, realm: null });
    expect(seen.map((i) => i.method).sort()).toEqual(["balance", "has_character", "id_of_owner", "is_enlisted"]);
    for (const i of seen) expect(i.args).toEqual([VIEWER]);
  });
});
