import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Address, Contract, nativeToScVal, rpc, StrKey, xdr, type Transaction } from "@stellar/stellar-sdk";
import { deriveWalletAddress, fromBase64Url, toBase64Url, WEBAUTHN_VERIFIER_ADDRESS } from "../wallet/kit-config";
import { MemoryPasskeyStore, registerPasskey, verifyProfileSignature, walletPasskeySigners, type WalletSigners } from "./passkeys";

/**
 * A software authenticator: a real P-256 key signs a real WebAuthn assertion (authenticator data ‖
 * sha256(clientDataJSON), DER ECDSA), exactly what a browser's navigator.credentials.get returns.
 */
function authenticator(credential = "cred-" + Math.random().toString(36).slice(2)) {
  const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  const jwk = publicKey.export({ format: "jwk" }) as { x: string; y: string };
  const raw = new Uint8Array([4, ...Buffer.from(jwk.x, "base64url"), ...Buffer.from(jwk.y, "base64url")]);
  const credentialId = toBase64Url(new TextEncoder().encode(credential));
  const sha256 = (data: Uint8Array | string) => createHash("sha256").update(data).digest();

  function assert(message: string, opts: { origin?: string; rpId?: string; flags?: number; challengeOf?: string } = {}) {
    const origin = opts.origin ?? "http://localhost:3000";
    const challenge = toBase64Url(sha256(opts.challengeOf ?? message));
    const clientDataJSON = Buffer.from(JSON.stringify({ type: "webauthn.get", challenge, origin, crossOrigin: false }));
    const authData = Buffer.concat([sha256(opts.rpId ?? new URL(origin).hostname), Buffer.from([opts.flags ?? 0x05]), Buffer.from([0, 0, 0, 0])]);
    const signature = sign("sha256", Buffer.concat([authData, sha256(clientDataJSON)]), privateKey);
    return JSON.stringify({
      id: credentialId,
      rawId: credentialId,
      type: "public-key",
      clientExtensionResults: {},
      response: { clientDataJSON: toBase64Url(clientDataJSON), authenticatorData: toBase64Url(authData), signature: toBase64Url(signature) },
    });
  }

  const address = deriveWalletAddress(new TextEncoder().encode(credential));
  /** the signer key data the kit's constructor writes on chain: public key ‖ credential id */
  const keyData = new Uint8Array([...raw, ...fromBase64Url(credentialId)]);
  return { address, credentialId, publicKey: toBase64Url(raw), keyData, assert };
}

const ORIGINS = ["http://localhost:3000"];
const MESSAGE = "jagomoko: set my character name\nName: Alice";

type Authenticator = ReturnType<typeof authenticator>;
const body = (a: Authenticator, publicKey = a.publicKey) => ({ address: a.address, credentialId: a.credentialId, publicKey });

/** The chain, faked: which wallets are deployed, with which passkey signers. Only the RPC is fake. */
function chain(wallets: Record<string, Uint8Array[]> = {}) {
  const signers = vi.fn<WalletSigners>(async (address) => wallets[address] ?? null);
  return { wallets, signers };
}

async function registered() {
  const a = authenticator();
  const store = new MemoryPasskeyStore();
  const c = chain({ [a.address]: [a.keyData] });
  expect(await registerPasskey(body(a), store, c.signers)).toEqual({ ok: true, created: true });
  return { a, store, chain: c, ctx: { store, origins: ORIGINS, signers: c.signers } };
}

afterEach(() => vi.restoreAllMocks());

describe("verifyProfileSignature", () => {
  it("accepts the registered passkey's assertion over sha256(message)", async () => {
    const { a, ctx } = await registered();
    expect(await verifyProfileSignature(a.address, MESSAGE, a.assert(MESSAGE), ctx)).toBe(true);
  });

  it("refuses another message, origin, RP id, or an assertion without user verification", async () => {
    const { a, ctx } = await registered();
    expect(await verifyProfileSignature(a.address, MESSAGE + "!", a.assert(MESSAGE), ctx)).toBe(false);
    expect(await verifyProfileSignature(a.address, MESSAGE, a.assert(MESSAGE, { origin: "https://evil.example" }), ctx)).toBe(false);
    expect(await verifyProfileSignature(a.address, MESSAGE, a.assert(MESSAGE, { rpId: "evil.example" }), ctx)).toBe(false);
    expect(await verifyProfileSignature(a.address, MESSAGE, a.assert(MESSAGE, { flags: 0x01 }), ctx)).toBe(false);
  });

  it("refuses another passkey, an account with none on file, and junk", async () => {
    const { a, ctx } = await registered();
    const other = authenticator();
    expect(await verifyProfileSignature(a.address, MESSAGE, other.assert(MESSAGE), ctx)).toBe(false);
    expect(await verifyProfileSignature(other.address, MESSAGE, other.assert(MESSAGE), ctx)).toBe(false);
    expect(await verifyProfileSignature(a.address, MESSAGE, "not json", ctx)).toBe(false);
    expect(await verifyProfileSignature(a.address, MESSAGE, "null", ctx)).toBe(false);
  });

  it("trusts a filed key only while it is the wallet's signer on chain", async () => {
    // a key filed before the deploy landed (or one the chain no longer has) signs nothing
    const a = authenticator();
    const store = new MemoryPasskeyStore();
    const c = chain();
    expect(await registerPasskey(body(a), store, c.signers)).toEqual({ ok: true, created: true });
    const ctx = { store, origins: ORIGINS, signers: c.signers };
    expect(await verifyProfileSignature(a.address, MESSAGE, a.assert(MESSAGE), ctx)).toBe(false);
    c.wallets[a.address] = [authenticator().keyData];
    expect(await verifyProfileSignature(a.address, MESSAGE, a.assert(MESSAGE), ctx)).toBe(false);
    c.wallets[a.address] = [a.keyData];
    expect(await verifyProfileSignature(a.address, MESSAGE, a.assert(MESSAGE), ctx)).toBe(true);
  });
});

describe("registerPasskey", () => {
  it("before the deploy lands: files the first key for the derived address; the same key again is fine", async () => {
    const a = authenticator();
    const store = new MemoryPasskeyStore();
    const { signers } = chain();
    expect(await registerPasskey(body(a), store, signers)).toEqual({ ok: true, created: true });
    expect(await registerPasskey(body(a), store, signers)).toEqual({ ok: true, created: false });
    expect(await registerPasskey(body(a, authenticator().publicKey), store, signers)).toMatchObject({ ok: false, status: 409 });
    expect((await store.get(a.address))?.publicKey).toBe(a.publicKey);
  });

  it("once deployed: refuses a front-runner's key for the victim's (public) credential id", async () => {
    const victim = authenticator();
    const store = new MemoryPasskeyStore();
    const { signers } = chain({ [victim.address]: [victim.keyData] });
    const bot = authenticator();
    expect(await registerPasskey(body(victim, bot.publicKey), store, signers)).toMatchObject({ ok: false, status: 403 });
    expect(await store.get(victim.address)).toBeNull();
    expect(await registerPasskey(body(victim), store, signers)).toEqual({ ok: true, created: true });
  });

  it("once deployed: the wallet's real signer replaces a key filed earlier by someone else (no permanent 409)", async () => {
    const victim = authenticator();
    const store = new MemoryPasskeyStore();
    const c = chain();
    // a bot saw the credential id in flight and filed its own key before the deploy landed
    expect(await registerPasskey(body(victim, authenticator().publicKey), store, c.signers)).toEqual({ ok: true, created: true });
    c.wallets[victim.address] = [victim.keyData];
    expect(await registerPasskey(body(victim), store, c.signers)).toEqual({ ok: true, created: true });
    expect((await store.get(victim.address))?.publicKey).toBe(victim.publicKey);
    expect(await registerPasskey(body(victim), store, c.signers)).toEqual({ ok: true, created: false });
  });

  it("files a key only under the wallet address its credential derives", async () => {
    const a = authenticator();
    const b = authenticator();
    const store = new MemoryPasskeyStore();
    const { signers } = chain();
    expect(await registerPasskey({ address: b.address, credentialId: a.credentialId, publicKey: a.publicKey }, store, signers)).toMatchObject({ ok: false, status: 400 });
    expect(await store.get(b.address)).toBeNull();
    expect(signers).not.toHaveBeenCalled();
  });

  it("refuses malformed input", async () => {
    const a = authenticator();
    const store = new MemoryPasskeyStore();
    const { signers } = chain();
    const cases = [
      null,
      { address: "GABC", credentialId: a.credentialId, publicKey: a.publicKey },
      { address: a.address, credentialId: "a+b", publicKey: a.publicKey },
      { address: a.address, credentialId: a.credentialId, publicKey: toBase64Url(new Uint8Array(64)) },
      { address: a.address, credentialId: a.credentialId, publicKey: toBase64Url(new Uint8Array(65)) },
    ];
    for (const b of cases) expect(await registerPasskey(b, store, signers)).toMatchObject({ ok: false, status: 400 });
  });
});

describe("walletPasskeySigners (the RPC faked)", () => {
  const wallet = deriveWalletAddress(new TextEncoder().encode("signers-test"));
  const scAddr = (a: string) => xdr.ScVal.scvAddress(Address.fromString(a).toScAddress());
  const external = (verifier: string, keyData: Uint8Array) => xdr.ScVal.scvVec([xdr.ScVal.scvSymbol("External"), scAddr(verifier), xdr.ScVal.scvBytes(keyData)]);
  const field = (key: string, val: xdr.ScVal) => new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol(key), val });

  /** ContextRule as the v0.8.0 account returns it (fields sorted by name). */
  function contextRule(signers: xdr.ScVal[]) {
    return xdr.ScVal.scvMap([
      field("context_type", xdr.ScVal.scvVec([xdr.ScVal.scvSymbol("Default")])),
      field("id", nativeToScVal(0, { type: "u32" })),
      field("name", nativeToScVal("default", { type: "string" })),
      field("policies", xdr.ScVal.scvVec([])),
      field("policy_ids", xdr.ScVal.scvVec([])),
      field("signer_ids", xdr.ScVal.scvVec([])),
      field("signers", xdr.ScVal.scvVec(signers)),
      field("valid_until", xdr.ScVal.scvVoid()),
    ]);
  }

  function fakeRpc(deployed: boolean, rule: xdr.ScVal) {
    const entries = vi.spyOn(rpc.Server.prototype, "getLedgerEntries").mockImplementation(async (...keys) => {
      expect(keys.map((k) => k.toXdr("base64"))).toEqual([new Contract(wallet).getFootprint().toXdr("base64")]);
      return { latestLedger: 1, entries: deployed ? [{ key: keys[0], val: {} }] : [] } as never;
    });
    const asked: string[] = [];
    const sim = vi.spyOn(rpc.Server.prototype, "simulateTransaction").mockImplementation(async (tx) => {
      const op = (tx as Transaction).operations[0] as unknown as { func: xdr.HostFunction };
      if (op.func.type !== "hostFunctionTypeInvokeContract") throw new Error("not a call");
      const call = op.func.invokeContract;
      asked.push(`${Address.fromScAddress(call.contractAddress).toString()}.${call.functionName.toString()}(${call.args.map((a) => a.toXdr("base64")).join()})`);
      return { id: "1", latestLedger: 1, events: [], _parsed: true, minResourceFee: "0", result: { auth: [], retval: rule } } as never;
    });
    return { entries, sim, asked };
  }

  it("is null for a wallet that is not deployed, without simulating", async () => {
    const { sim } = fakeRpc(false, contextRule([]));
    expect(await walletPasskeySigners(wallet)).toBeNull();
    expect(sim).not.toHaveBeenCalled();
  });

  it("reads rule 0 and keeps the passkey signers on our verifier", async () => {
    const mine = new Uint8Array([4, ...new Uint8Array(64).fill(1), 9, 9]);
    const foreign = new Uint8Array([4, ...new Uint8Array(64).fill(2), 8]);
    const rule = contextRule([
      external(WEBAUTHN_VERIFIER_ADDRESS, mine),
      external(StrKey.encodeContract(new Uint8Array(32).fill(3)), foreign),
      xdr.ScVal.scvVec([xdr.ScVal.scvSymbol("Delegated"), scAddr(StrKey.encodeEd25519PublicKey(new Uint8Array(32).fill(4)))]),
    ]);
    const { asked } = fakeRpc(true, rule);
    expect(await walletPasskeySigners(wallet)).toEqual([mine]);
    expect(asked).toEqual([`${wallet}.get_context_rule(${nativeToScVal(0, { type: "u32" }).toXdr("base64")})`]);
  });
});
