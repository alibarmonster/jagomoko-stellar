import { Address, Contract, hash, nativeToScVal, rpc, StrKey } from "@stellar/stellar-sdk";
import { verifyAuthenticationResponse, type AuthenticationResponseJSON } from "@simplewebauthn/server";
import { isoCBOR } from "@simplewebauthn/server/helpers";
import { RPC_URL } from "../chain/config";
import { readContractValue } from "../chain/reads";
import { deriveWalletAddress, fromBase64Url, toBase64Url, WEBAUTHN_VERIFIER_ADDRESS } from "../wallet/kit-config";
import { kv, kvConfigured } from "./kv";

/**
 * Which passkey signs for which smart account, so /api/profile can check a name change without a
 * transaction. The chain is the authority: the wallet's signer key data (public key ‖ credential id)
 * is in its default context rule, which is where smart-account-kit itself checks ownership on connect
 * (dist/kit/wallet-ops.js: readContextRule(contractId, 0), then signerMatchesCredential).
 *
 *  - Once the wallet is deployed, a key is filed only if it is that on-chain signer, and it replaces
 *    whatever was filed before: a bot that read the credential id from the deploy cannot file its key.
 *  - Before the deploy lands (the browser registers first, while the credential id is still private to
 *    it), the first key for the address the credential derives is filed.
 *  - A signature is accepted only when the filed key is the wallet's signer on chain at that moment, so
 *    a key filed before the deploy that the chain does not confirm never signs anything.
 */

export interface PasskeyRecord {
  /** base64url WebAuthn credential id */
  credentialId: string;
  /** base64url 65-byte uncompressed P-256 public key (0x04 ‖ x ‖ y) */
  publicKey: string;
}

export interface PasskeyStore {
  get(address: string): Promise<PasskeyRecord | null>;
  /** Files the record unless the account already has one. True when this call filed it. */
  setIfAbsent(address: string, record: PasskeyRecord): Promise<boolean>;
  /** Files the record, replacing any other (only for a key the chain confirmed). */
  set(address: string, record: PasskeyRecord): Promise<void>;
}

/** The passkey signers' key data (public key ‖ credential id) of a wallet, or null when it is not deployed. */
export type WalletSigners = (address: string) => Promise<Uint8Array[] | null>;

const keyOf = (address: string) => `passkey:${address.toUpperCase()}`;

/** In memory: a single dev server. A restart forgets, and the next sign-in registers again. */
export class MemoryPasskeyStore implements PasskeyStore {
  private readonly records = new Map<string, PasskeyRecord>();
  async get(address: string) {
    return this.records.get(keyOf(address)) ?? null;
  }
  async setIfAbsent(address: string, record: PasskeyRecord) {
    if (this.records.has(keyOf(address))) return false;
    this.records.set(keyOf(address), record);
    return true;
  }
  async set(address: string, record: PasskeyRecord) {
    this.records.set(keyOf(address), record);
  }
}

/** Upstash Redis (lib/server/kv.ts): `passkey:<C-address>`, set with NX so the first key stays. */
export class RedisPasskeyStore implements PasskeyStore {
  async get(address: string) {
    const text = await kv<string | null>(["GET", keyOf(address)]);
    return text ? (JSON.parse(text) as PasskeyRecord) : null;
  }
  async setIfAbsent(address: string, record: PasskeyRecord) {
    return (await kv<string | null>(["SET", keyOf(address), JSON.stringify(record), "NX"])) === "OK";
  }
  async set(address: string, record: PasskeyRecord) {
    await kv(["SET", keyOf(address), JSON.stringify(record)]);
  }
}

let server: rpc.Server | undefined;

/**
 * The wallet's passkey signers from the chain: null when its contract instance does not exist yet,
 * else the key data of every External signer on our WebAuthn verifier in context rule 0 (the rule the
 * kit's constructor fills and checks on connect). Throws when the RPC cannot be read.
 */
export async function walletPasskeySigners(address: string): Promise<Uint8Array[] | null> {
  server ??= new rpc.Server(RPC_URL);
  const instance = await server.getLedgerEntries(new Contract(address).getFootprint());
  if (instance.entries.length === 0) return null;
  const rule = await readContractValue(address, "get_context_rule", [nativeToScVal(0, { type: "u32" })]);
  const signers = rule.type === "scvMap" ? rule.map?.find((e) => e.key.type === "scvSymbol" && e.key.sym.toString() === "signers")?.val : undefined;
  const keys: Uint8Array[] = [];
  for (const signer of signers?.type === "scvVec" ? (signers.vec ?? []) : []) {
    const [tag, verifier, keyData] = signer.type === "scvVec" ? (signer.vec ?? []) : [];
    if (tag?.type !== "scvSymbol" || tag.sym.toString() !== "External") continue;
    if (verifier?.type !== "scvAddress" || Address.fromScAddress(verifier.address).toString() !== WEBAUTHN_VERIFIER_ADDRESS) continue;
    if (keyData?.type === "scvBytes") keys.push(keyData.bytes.toBytes());
  }
  return keys;
}

const sameBytes = (a: Uint8Array, b: Uint8Array) => a.length === b.length && a.every((v, i) => v === b[i]);
const keyDataOf = (record: PasskeyRecord) => new Uint8Array([...fromBase64Url(record.publicKey), ...fromBase64Url(record.credentialId)]);
const onChain = (keys: Uint8Array[], record: PasskeyRecord) => keys.some((k) => sameBytes(k, keyDataOf(record)));

const g = globalThis as typeof globalThis & { __jagomokoPasskeys?: PasskeyStore };
export function passkeyStore(): PasskeyStore {
  g.__jagomokoPasskeys ??= kvConfigured() ? new RedisPasskeyStore() : new MemoryPasskeyStore();
  return g.__jagomokoPasskeys;
}

export type Registration = { ok: true; created: boolean } | { ok: false; status: 400 | 403 | 409; error: string };

/** Checks and files a passkey for an account (see the note at the top). Throws when the chain cannot be read. */
export async function registerPasskey(body: unknown, store: PasskeyStore, signers: WalletSigners): Promise<Registration> {
  const { address, credentialId, publicKey } = (body && typeof body === "object" ? body : {}) as Record<string, unknown>;
  if (typeof address !== "string" || !StrKey.isValidContract(address)) return { ok: false, status: 400, error: "That is not an account address." };
  if (typeof credentialId !== "string" || typeof publicKey !== "string" || credentialId.length > 1_400 || publicKey.length > 200) {
    return { ok: false, status: 400, error: "Send the passkey's credential id and public key." };
  }
  let id: Uint8Array;
  let key: Uint8Array;
  try {
    id = fromBase64Url(credentialId);
    key = fromBase64Url(publicKey);
  } catch {
    return { ok: false, status: 400, error: "Send the passkey's credential id and public key." };
  }
  if (id.length === 0 || key.length !== 65 || key[0] !== 0x04) return { ok: false, status: 400, error: "That is not a passkey public key." };
  if (deriveWalletAddress(id) !== address) return { ok: false, status: 400, error: "That passkey does not belong to this account." };

  const record = { credentialId: toBase64Url(id), publicKey: toBase64Url(key) };
  const same = (r: PasskeyRecord | null) => r !== null && r.credentialId === record.credentialId && r.publicKey === record.publicKey;

  const keys = await signers(address);
  if (keys !== null) {
    // deployed: the chain decides, and its signer replaces anything filed before
    if (!onChain(keys, record)) return { ok: false, status: 403, error: "That passkey is not this account's signer." };
    if (same(await store.get(address))) return { ok: true, created: false };
    await store.set(address, record);
    return { ok: true, created: true };
  }
  // not deployed yet: first come, until the chain says otherwise
  if (await store.setIfAbsent(address, record)) return { ok: true, created: true };
  if (same(await store.get(address))) return { ok: true, created: false };
  return { ok: false, status: 409, error: "This account already has a passkey on file." };
}

/** The raw P-256 point as the COSE key @simplewebauthn/server checks signatures with. */
function coseKey(raw: Uint8Array): Uint8Array<ArrayBuffer> {
  const encoded = isoCBOR.encode(
    new Map<number, number | Uint8Array>([
      [1, 2], // kty: EC2
      [3, -7], // alg: ES256
      [-1, 1], // crv: P-256
      [-2, raw.slice(1, 33)],
      [-3, raw.slice(33, 65)],
    ]),
  );
  return new Uint8Array(encoded);
}

export interface SignatureContext {
  store: PasskeyStore;
  /** the wallet's signers on chain (walletPasskeySigners in production) */
  signers: WalletSigners;
  /** the site's origins the passkey may have signed on (https://host[:port]) */
  origins: string[];
}

/**
 * True if `signature` (the JSON WebAuthn assertion from the wallet's signMessage) was made over
 * sha256(message) by the passkey filed for `address`, on one of our origins, with user verification,
 * and that passkey is the wallet's signer on chain. Throws when the chain cannot be read.
 * The signature counter is not tracked (synced passkeys report 0); the signed message carries its own
 * time and the profile store refuses anything not newer than the last change.
 */
export async function verifyProfileSignature(address: string, message: string, signature: string, ctx: SignatureContext): Promise<boolean> {
  const record = await ctx.store.get(address);
  if (!record) return false;
  let response: AuthenticationResponseJSON;
  try {
    response = JSON.parse(signature) as AuthenticationResponseJSON;
  } catch {
    return false;
  }
  if (!response || typeof response !== "object" || response.id !== record.credentialId || response.rawId !== record.credentialId) return false;
  const keys = await ctx.signers(address);
  if (keys === null || !onChain(keys, record)) return false;
  try {
    const { verified } = await verifyAuthenticationResponse({
      response,
      expectedChallenge: toBase64Url(hash(new TextEncoder().encode(message))),
      expectedOrigin: ctx.origins,
      expectedRPID: ctx.origins.map((o) => new URL(o).hostname),
      expectedType: "webauthn.get",
      credential: { id: record.credentialId, publicKey: coseKey(fromBase64Url(record.publicKey)), counter: 0 },
      requireUserVerification: true,
    });
    return verified;
  } catch {
    return false;
  }
}
