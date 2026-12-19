import { describe, expect, it } from "vitest";
import { EMPTY_NAME_BOOK, profileMessage } from "../profile/name";
import { deriveWalletAddress, fromBase64Url, toBase64Url } from "../wallet/kit-config";
import { MemoryPasskeyStore } from "./passkeys";
import { handlePasskeyPost, handleProfileGet, handleProfilePost, type ProfileDeps } from "./profile-routes";
import type { ClaimResult, Profile, ProfileStore } from "./profiles";
import { RateLimiter } from "./ratelimit";

const ALICE = "CDKZKXAKHXCA76CEWQOGBAH2SG6I4YY2EWZUGJ4RSAR6P3R5VGF2WN5M";
const NOW = Date.UTC(2026, 9, 6, 12);
const NETWORK = "Test SDF Network ; September 2015";

class MemoryStore implements ProfileStore {
  profiles: Profile[] = [];
  async book() {
    return EMPTY_NAME_BOOK;
  }
  async byUser(userId: string) {
    return this.profiles.find((p) => p.userId === userId) ?? null;
  }
  async claim(p: Profile): Promise<ClaimResult> {
    if (this.profiles.some((x) => x.name.toLowerCase() === p.name.toLowerCase() && x.address !== p.address)) return { ok: false, reason: "taken" };
    this.profiles = [...this.profiles.filter((x) => x.address !== p.address), p];
    return { ok: true };
  }
}

/**
 * A signature is valid when it is "0x" + hex of the exact message it signs (the real check, a WebAuthn
 * assertion by the account's passkey, is covered in passkeys.test.ts).
 */
function setup(over: Partial<ProfileDeps> = {}) {
  const store = new MemoryStore();
  const deps: ProfileDeps = {
    verifySignature: async (_address, message, signature) => signature === toHex(message),
    isGuildHandle: async (key) => key === "neon",
    store,
    writes: new RateLimiter(10, 60_000, () => NOW),
    reads: new RateLimiter(10, 60_000, () => NOW),
    passkeys: new MemoryPasskeyStore(),
    walletSigners: async () => null, // not deployed yet, unless a test says otherwise
    registrations: new RateLimiter(10, 60_000, () => NOW),
    network: NETWORK,
    now: () => NOW,
    ...over,
  };
  return { deps, store };
}

const toHex = (text: string) => `0x${Buffer.from(text, "utf8").toString("hex")}`;

function post(body: unknown, path = "/api/profile") {
  return new Request(`http://localhost${path}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: typeof body === "string" ? body : JSON.stringify(body),
  });
}

/** A request alice really signed. The account is the identity: it signs as itself. */
function signed(name: string, opts: { userId?: string; issuedAt?: number; address?: string } = {}) {
  const issuedAt = opts.issuedAt ?? NOW - 1_000;
  const address = opts.address ?? ALICE;
  const message = profileMessage({ address, name, userId: opts.userId ?? address, network: NETWORK, issuedAt });
  return { address, name, issuedAt, signature: toHex(message) };
}

const get = (address: string | null = ALICE) => new Request(`http://localhost/api/profile${address === null ? "" : `?address=${address}`}`);

describe("POST /api/profile", () => {
  it("saves a name signed by the account, and GET reads it back by account", async () => {
    const { deps } = setup();
    const res = await handleProfilePost(post(signed("Ada")), deps);
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ address: ALICE, name: "Ada" });

    expect(await (await handleProfileGet(get(), deps)).json()).toEqual({ address: ALICE, name: "Ada" });
    expect(await (await handleProfileGet(get(ALICE.toLowerCase()), deps)).json()).toEqual({ address: ALICE, name: "Ada" });
    expect((await handleProfileGet(get("CBIHIFQARCBT7ZFG5BEI4D2YR26TV3UKS7I5A4WFLQZDI3MXKNRKKG2C"), deps)).status).toBe(404);
    expect((await handleProfileGet(get(null), deps)).status).toBe(400);
    expect((await handleProfileGet(get("0x12"), deps)).status).toBe(400);
  });

  it("needs the account's own signature", async () => {
    const { deps } = setup();
    expect((await handleProfilePost(post({ ...signed("Ada"), signature: "0xdead" }), deps)).status).toBe(401);
  });

  it("refuses a signature made for another name, user or account", async () => {
    const { deps } = setup();
    const forOther = signed("Ada", { userId: "CBIHIFQARCBT7ZFG5BEI4D2YR26TV3UKS7I5A4WFLQZDI3MXKNRKKG2C" }); // signed as someone else
    expect((await handleProfilePost(post(forOther), deps)).status).toBe(401);
    const swapped = { ...signed("Ada"), name: "Grace" };
    expect((await handleProfilePost(post(swapped), deps)).status).toBe(401);
  });

  it("refuses old or future-dated requests", async () => {
    const { deps } = setup();
    expect((await handleProfilePost(post(signed("Ada", { issuedAt: NOW - 6 * 60_000 })), deps)).status).toBe(400);
    expect((await handleProfilePost(post(signed("Ada", { issuedAt: NOW + 2 * 60_000 })), deps)).status).toBe(400);
  });

  it("refuses reserved names, guild handles and taken names", async () => {
    const { deps, store } = setup();
    expect((await handleProfilePost(post(signed("Anonymous")), deps)).status).toBe(400);
    expect((await handleProfilePost(post(signed("Neon")), deps)).status).toBe(409);
    store.profiles.push({ address: "CBIHIFQARCBT7ZFG5BEI4D2YR26TV3UKS7I5A4WFLQZDI3MXKNRKKG2C", name: "Ada", userId: "u2", updatedAt: 1 });
    const taken = await handleProfilePost(post(signed("ada")), deps);
    expect(taken.status).toBe(409);
    expect(await taken.json()).toEqual({ error: "That name is taken. Pick another one." });
  });

  it("refuses malformed bodies", async () => {
    const { deps } = setup();
    expect((await handleProfilePost(post("{oops"), deps)).status).toBe(400);
    expect((await handleProfilePost(post([1, 2]), deps)).status).toBe(400);
    expect((await handleProfilePost(post({ ...signed("Ada"), address: "0x123" }), deps)).status).toBe(400);
    expect((await handleProfilePost(post({ ...signed("Ada"), signature: "" }), deps)).status).toBe(400);
    expect((await handleProfilePost(post({ ...signed("Ada"), signature: "x".repeat(8_001) }), deps)).status).toBe(400);
    expect((await handleProfilePost(post({ ...signed("Ada"), issuedAt: "soon" }), deps)).status).toBe(400);
  });

  it("says so when the chain cannot be asked", async () => {
    const { deps } = setup({ verifySignature: async () => Promise.reject(new Error("rpc down")) });
    expect((await handleProfilePost(post(signed("Ada")), deps)).status).toBe(503);
  });

  it("limits name changes per account", async () => {
    const { deps } = setup({ writes: new RateLimiter(1, 60_000, () => NOW) });
    expect((await handleProfilePost(post(signed("Ada")), deps)).status).toBe(200);
    expect((await handleProfilePost(post(signed("Grace")), deps)).status).toBe(429);
  });
});

describe("POST /api/profile/passkey", () => {
  const credential = new TextEncoder().encode("profile-routes-credential");
  const address = deriveWalletAddress(credential);
  const publicKey = toBase64Url(new Uint8Array([4, ...new Uint8Array(64).fill(7)]));
  const body = { address, credentialId: toBase64Url(credential), publicKey };

  it("files the account's passkey once (trust on first use)", async () => {
    const { deps } = setup();
    expect((await handlePasskeyPost(post(body, "/api/profile/passkey"), deps)).status).toBe(201);
    expect((await handlePasskeyPost(post(body, "/api/profile/passkey"), deps)).status).toBe(200);
    const other = { ...body, publicKey: toBase64Url(new Uint8Array([4, ...new Uint8Array(64).fill(8)])) };
    expect((await handlePasskeyPost(post(other, "/api/profile/passkey"), deps)).status).toBe(409);
    expect(await deps.passkeys.get(address)).toEqual({ credentialId: body.credentialId, publicKey });
  });

  it("refuses a key for a wallet its credential would not deploy, and junk", async () => {
    const { deps } = setup();
    expect((await handlePasskeyPost(post({ ...body, address: ALICE }, "/api/profile/passkey"), deps)).status).toBe(400);
    expect((await handlePasskeyPost(post("{oops", "/api/profile/passkey"), deps)).status).toBe(400);
  });

  it("once the wallet is deployed, files only its on-chain signer (403 otherwise)", async () => {
    const onChain = new Uint8Array([...fromBase64Url(publicKey), ...credential]);
    const { deps } = setup({ walletSigners: async () => [onChain] });
    const other = { ...body, publicKey: toBase64Url(new Uint8Array([4, ...new Uint8Array(64).fill(8)])) };
    expect((await handlePasskeyPost(post(other, "/api/profile/passkey"), deps)).status).toBe(403);
    expect((await handlePasskeyPost(post(body, "/api/profile/passkey"), deps)).status).toBe(201);
  });

  it("says so when the chain cannot be read", async () => {
    const { deps } = setup({ walletSigners: async () => Promise.reject(new Error("rpc down")) });
    expect((await handlePasskeyPost(post(body, "/api/profile/passkey"), deps)).status).toBe(503);
  });

  it("limits registrations per client", async () => {
    const { deps } = setup({ registrations: new RateLimiter(1, 60_000, () => NOW) });
    expect((await handlePasskeyPost(post(body, "/api/profile/passkey"), deps)).status).toBe(201);
    expect((await handlePasskeyPost(post(body, "/api/profile/passkey"), deps)).status).toBe(429);
  });
});
