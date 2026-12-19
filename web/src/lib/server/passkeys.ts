import { hash, StrKey } from "@stellar/stellar-sdk";
import { verifyAuthenticationResponse, type AuthenticationResponseJSON } from "@simplewebauthn/server";
import { isoCBOR } from "@simplewebauthn/server/helpers";
import { deriveWalletAddress, fromBase64Url, toBase64Url } from "../wallet/kit-config";
import { kv, kvConfigured } from "./kv";

/**
 * Which passkey signs for which smart account, so /api/profile can check a name change without a
 * transaction. The browser registers its passkey's public key right after it creates (or signs in to)
 * a wallet, and the first key registered for an account is the one kept: trust on first use. The
 * address must be the one smart-account-kit derives from the credential id, so a key can only be
 * filed under the wallet that passkey would deploy; but whoever registers first for that address wins.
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
}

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
}

const g = globalThis as typeof globalThis & { __jagomokoPasskeys?: PasskeyStore };
export function passkeyStore(): PasskeyStore {
  g.__jagomokoPasskeys ??= kvConfigured() ? new RedisPasskeyStore() : new MemoryPasskeyStore();
  return g.__jagomokoPasskeys;
}

export type Registration = { ok: true; created: boolean } | { ok: false; status: 400 | 409; error: string };

/** Checks and files a passkey for an account (see the note at the top on trust on first use). */
export async function registerPasskey(body: unknown, store: PasskeyStore): Promise<Registration> {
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
  if (await store.setIfAbsent(address, record)) return { ok: true, created: true };
  const existing = await store.get(address);
  if (existing && existing.credentialId === record.credentialId && existing.publicKey === record.publicKey) return { ok: true, created: false };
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
  /** the site's origins the passkey may have signed on (https://host[:port]) */
  origins: string[];
}

/**
 * True if `signature` (the JSON WebAuthn assertion from the wallet's signMessage) was made over
 * sha256(message) by the passkey filed for `address`, on one of our origins, with user verification.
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
