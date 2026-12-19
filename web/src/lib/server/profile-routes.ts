import { isStellarAddress } from "../chain/address";
import { checkName, nameKey, PROFILE_MESSAGE_TTL_MS, profileMessage } from "../profile/name";
import { clientKey, readBody } from "./jsonrpc";
import { registerPasskey, type PasskeyStore, type WalletSigners } from "./passkeys";
import type { ProfileStore } from "./profiles";
import type { RateLimiter } from "./ratelimit";

/**
 * /api/profile: a viewer reads or sets their character's name, which is kept off chain (see
 * lib/profile/name.ts). The smart account is the identity: setting a name takes a signature by the
 * account's passkey (a WebAuthn assertion, checked against the key registered at
 * /api/profile/passkey, see lib/server/passkeys.ts), so only the account itself can name itself.
 * Reading is by account: names are public anyway, shown next to every character in the game.
 */

export interface ProfileDeps {
  /** True if `signature` is `address`'s signature of `message` (verifyProfileSignature in production). */
  verifySignature(address: string, message: string, signature: string): Promise<boolean>;
  /** True if a guild already goes by this handle key; false when that cannot be checked. */
  isGuildHandle(key: string): Promise<boolean>;
  store: ProfileStore;
  /** name changes, per account */
  writes: RateLimiter;
  /** reads, per client */
  reads: RateLimiter;
  /** which passkey signs for which account */
  passkeys: PasskeyStore;
  /** a wallet's passkey signers on chain, null before it is deployed (walletPasskeySigners in production) */
  walletSigners: WalletSigners;
  /** passkey registrations, per client */
  registrations: RateLimiter;
  /** the network passphrase, part of the signed message */
  network: string;
  now?: () => number;
}

const json = (body: unknown, status = 200, headers: HeadersInit = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store", ...headers } });
const problem = (status: number, message: string, headers?: HeadersInit) => json({ error: message }, status, headers);

function limited(limiter: RateLimiter, key: string): Response | null {
  const hit = limiter.take(key);
  return hit.ok ? null : problem(429, "Slow down a little.", { "retry-after": String(hit.retryAfterSeconds) });
}

/** GET /api/profile?address=C… : the name this account set, if any. */
export async function handleProfileGet(request: Request, deps: ProfileDeps): Promise<Response> {
  const slow = limited(deps.reads, clientKey(request));
  if (slow) return slow;
  const address = new URL(request.url).searchParams.get("address")?.toUpperCase() ?? "";
  if (!isStellarAddress(address)) return problem(400, "That is not an account address.");
  try {
    const profile = await deps.store.byUser(address);
    return profile ? json({ address: profile.address, name: profile.name }) : problem(404, "No name yet.");
  } catch {
    return problem(503, "Names are not available right now.");
  }
}

/** POST /api/profile  { address, name, issuedAt, signature } : sets your name. */
export async function handleProfilePost(request: Request, deps: ProfileDeps): Promise<Response> {
  const text = await readBody(request, 8 * 1024);
  if (text === null) return problem(413, "That request is too large.");
  let body: Record<string, unknown>;
  try {
    const parsed: unknown = JSON.parse(text);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) throw new Error("not an object");
    body = parsed as Record<string, unknown>;
  } catch {
    return problem(400, "Send an address, a name, a time and a signature.");
  }
  const { address, name, issuedAt, signature } = body;
  if (typeof address !== "string" || !isStellarAddress(address)) return problem(400, "That is not an account address.");
  if (typeof name !== "string" || name.length > 256) return problem(400, "Give your character a name.");
  if (typeof issuedAt !== "number" || !Number.isSafeInteger(issuedAt)) return problem(400, "That request has no time on it.");
  if (typeof signature !== "string" || signature.length === 0 || signature.length > 8_000) return problem(400, "That request is not signed.");
  // the account is the user: it signs as itself, and its budget is its own
  const account = address.toUpperCase();
  const slow = limited(deps.writes, account);
  if (slow) return slow;

  const checked = checkName(name);
  if (!checked.ok) return problem(400, checked.error);
  const now = (deps.now ?? Date.now)();
  if (issuedAt > now + 60_000 || now - issuedAt > PROFILE_MESSAGE_TTL_MS) return problem(400, "That request expired. Try again.");

  const message = profileMessage({ address: account, name: checked.name, userId: account, network: deps.network, issuedAt });
  let valid: boolean;
  try {
    valid = await deps.verifySignature(account, message, signature);
  } catch {
    return problem(503, "We couldn't check your account right now. Try again.");
  }
  if (!valid) return problem(401, "That signature doesn't match your account.");

  const guild = await deps.isGuildHandle(nameKey(checked.name)).catch(() => false);
  if (guild) return problem(409, "A guild already goes by that name. Pick another one.");

  let result;
  try {
    result = await deps.store.claim({ address: account, name: checked.name, userId: account, updatedAt: issuedAt });
  } catch {
    return problem(503, "We couldn't save your name. Try again.");
  }
  if (!result.ok) return problem(409, result.reason === "taken" ? "That name is taken. Pick another one." : "A newer change is already saved.");
  return json({ address: account, name: checked.name });
}

/** POST /api/profile/passkey  { address, credentialId, publicKey } : files the passkey that signs for an account. */
export async function handlePasskeyPost(request: Request, deps: ProfileDeps): Promise<Response> {
  const slow = limited(deps.registrations, clientKey(request));
  if (slow) return slow;
  const text = await readBody(request, 4 * 1024);
  if (text === null) return problem(413, "That request is too large.");
  let body: unknown;
  try {
    body = JSON.parse(text);
  } catch {
    return problem(400, "Send the account, the credential id and the public key.");
  }
  let result;
  try {
    result = await registerPasskey(body, deps.passkeys, deps.walletSigners);
  } catch {
    return problem(503, "We couldn't save your passkey right now. Try again.");
  }
  if (!result.ok) return problem(result.status, result.error);
  return json({ ok: true }, result.created ? 201 : 200);
}
