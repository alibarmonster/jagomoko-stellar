import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { describe, expect, it } from "vitest";
import { deriveWalletAddress, toBase64Url } from "../wallet/kit-config";
import { MemoryPasskeyStore, registerPasskey, verifyProfileSignature } from "./passkeys";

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
  return { address, credentialId, publicKey: toBase64Url(raw), assert };
}

const ORIGINS = ["http://localhost:3000"];
const MESSAGE = "jagomoko: set my character name\nName: Alice";

async function registered() {
  const a = authenticator();
  const store = new MemoryPasskeyStore();
  expect(await registerPasskey({ address: a.address, credentialId: a.credentialId, publicKey: a.publicKey }, store)).toEqual({ ok: true, created: true });
  return { a, store, ctx: { store, origins: ORIGINS } };
}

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
});

describe("registerPasskey (trust on first use)", () => {
  it("keeps the first key; the same key again is fine, another is refused", async () => {
    const { a, store } = await registered();
    expect(await registerPasskey({ address: a.address, credentialId: a.credentialId, publicKey: a.publicKey }, store)).toEqual({ ok: true, created: false });
    const intruder = authenticator();
    // the intruder's key under a's address: refused twice over (address mismatch, and a key is on file)
    expect(await registerPasskey({ address: a.address, credentialId: a.credentialId, publicKey: intruder.publicKey }, store)).toMatchObject({ ok: false, status: 409 });
    expect((await store.get(a.address))?.publicKey).toBe(a.publicKey);
  });

  it("files a key only under the wallet address its credential derives", async () => {
    const a = authenticator();
    const b = authenticator();
    const store = new MemoryPasskeyStore();
    expect(await registerPasskey({ address: b.address, credentialId: a.credentialId, publicKey: a.publicKey }, store)).toMatchObject({ ok: false, status: 400 });
    expect(await store.get(b.address)).toBeNull();
  });

  it("refuses malformed input", async () => {
    const a = authenticator();
    const store = new MemoryPasskeyStore();
    const cases = [
      null,
      { address: "GABC", credentialId: a.credentialId, publicKey: a.publicKey },
      { address: a.address, credentialId: "a+b", publicKey: a.publicKey },
      { address: a.address, credentialId: a.credentialId, publicKey: toBase64Url(new Uint8Array(64)) },
      { address: a.address, credentialId: a.credentialId, publicKey: toBase64Url(new Uint8Array(65)) },
    ];
    for (const body of cases) expect(await registerPasskey(body, store)).toMatchObject({ ok: false, status: 400 });
  });
});
