import { describe, expect, it, vi } from "vitest";
import { hash } from "@stellar/stellar-sdk";
import { MemoryStorage, SmartAccountKit } from "smart-account-kit";
import { createCalls } from "../chain/calls";
import { CONTRACTS, NETWORK_PASSPHRASE, RPC_URL } from "../chain/config";
import { friendlyError } from "../chain/errors";
import { ACCOUNT_WASM_HASH, RELAYER_URL, WEBAUTHN_VERIFIER_ADDRESS } from "./kit-config";
import { createWalletController, makeAccount, type WalletDeps, type WalletKit } from "./use-smart-account";

const NO_PASSKEYS = "This browser can't use passkeys. Try Chrome, Safari or Edge.";
const cancelled = () => new DOMException("The operation either timed out or was not allowed.", "NotAllowedError");

/** The real kit; only WebAuthn is faked (the kit's own `webAuthn` seam). Nothing here reaches the network. */
function realKit(webAuthn: { startRegistration: () => Promise<never>; startAuthentication: () => Promise<never> }) {
  return new SmartAccountKit({
    rpcUrl: RPC_URL,
    networkPassphrase: NETWORK_PASSPHRASE,
    accountWasmHash: ACCOUNT_WASM_HASH,
    webauthnVerifierAddress: WEBAUTHN_VERIFIER_ADDRESS,
    relayerUrl: RELAYER_URL,
    indexerUrl: false,
    rpId: "localhost",
    allowedOrigins: ["http://localhost:3000"],
    storage: new MemoryStorage(),
    externalSignerStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
    webAuthn: webAuthn as never,
  });
}

function setup(opts: { supported?: boolean; registration?: () => Promise<never>; authentication?: () => Promise<never> } = {}) {
  const webAuthn = {
    startRegistration: vi.fn(opts.registration ?? (() => Promise.reject(cancelled()))),
    startAuthentication: vi.fn(opts.authentication ?? (() => Promise.reject(cancelled()))),
  };
  const kit = realKit(webAuthn);
  const deps: WalletDeps = {
    kit: () => kit,
    webauthnSupported: () => opts.supported ?? true,
    buildTransaction: vi.fn(),
    signChallenge: vi.fn(),
    registerPasskey: vi.fn(async () => {}),
  };
  const wallet = createWalletController(deps);
  const seen: string[] = [];
  wallet.subscribe(() => seen.push(wallet.get().state.status));
  return { wallet, webAuthn, deps, seen };
}

describe("wallet: passkey cancelled or unsupported (Review Focus #5)", () => {
  it("cancelled_passkey_returns_to_retryable_state", async () => {
    const { wallet, webAuthn, seen } = setup();
    await expect(wallet.create()).resolves.toEqual({ ok: false, error: "Cancelled." });
    expect(seen).toEqual(["starting", "off"]);
    expect(wallet.get()).toEqual({ state: { status: "off" }, error: "Cancelled." });

    // and it can simply be tried again, by either button
    await expect(wallet.create()).resolves.toEqual({ ok: false, error: "Cancelled." });
    await expect(wallet.connect()).resolves.toEqual({ ok: false, error: "Cancelled." });
    expect(webAuthn.startRegistration).toHaveBeenCalledTimes(2);
    expect(webAuthn.startAuthentication).toHaveBeenCalledTimes(1);
    expect(seen).toEqual(["starting", "off", "starting", "off", "starting", "off"]);
    expect(wallet.get().state).toEqual({ status: "off" });
  });

  it("webauthn_unavailable_sets_error, without ever starting", async () => {
    const { wallet, webAuthn, seen } = setup({ supported: false });
    await expect(wallet.create()).resolves.toEqual({ ok: false, error: NO_PASSKEYS });
    await expect(wallet.connect()).resolves.toEqual({ ok: false, error: NO_PASSKEYS });
    expect(wallet.get()).toEqual({ state: { status: "off" }, error: NO_PASSKEYS });
    expect(seen).not.toContain("starting");
    expect(webAuthn.startRegistration).not.toHaveBeenCalled();
    expect(webAuthn.startAuthentication).not.toHaveBeenCalled();
  });

  it("a browser that throws NotSupportedError mid-ceremony also lands on off", async () => {
    const { wallet } = setup({ registration: () => Promise.reject(new DOMException("WebAuthn is not supported", "NotSupportedError")) });
    await expect(wallet.create()).resolves.toEqual({ ok: false, error: NO_PASSKEYS });
    expect(wallet.get().state).toEqual({ status: "off" });
  });

  it("restore with no stored session stays off quietly, and never prompts", async () => {
    const { wallet, webAuthn } = setup();
    await expect(wallet.restore()).resolves.toEqual({ ok: true });
    expect(wallet.get()).toEqual({ state: { status: "off" }, error: null });
    expect(webAuthn.startAuthentication).not.toHaveBeenCalled();
  });

  it("a failed deploy leaves the viewer off with the reason, never stuck starting", async () => {
    const kit = {
      createWallet: vi.fn(async () => ({ submitResult: { success: false, error: new Error("Transaction fee (9 stroops) exceeds remaining budget (1 stroops).") } })),
    } as unknown as WalletKit;
    const wallet = createWalletController({ kit: () => kit, webauthnSupported: () => true, buildTransaction: vi.fn(), signChallenge: vi.fn(), registerPasskey: vi.fn() });
    await expect(wallet.create("Alice")).resolves.toEqual({ ok: false, error: "We couldn't cover the network fee just now. Try again in a moment." });
    expect(kit.createWallet).toHaveBeenCalledWith("jagomoko", "Alice", { autoSubmit: true });
    expect(wallet.get().state).toEqual({ status: "off" });
  });

  it("a created wallet is ready, and its passkey is registered for /api/profile", async () => {
    const publicKey = new Uint8Array(65).fill(4);
    const kit = {
      contractId: "CWALLET",
      credentialId: "cred-1",
      createWallet: vi.fn(async () => ({ contractId: "CWALLET", credentialId: "cred-1", publicKey, submitResult: { success: true, hash: "h", ledger: 9 } })),
    } as unknown as WalletKit;
    const registerPasskey = vi.fn(async () => {});
    const wallet = createWalletController({ kit: () => kit, webauthnSupported: () => true, buildTransaction: vi.fn(), signChallenge: vi.fn(), registerPasskey });
    await expect(wallet.create()).resolves.toEqual({ ok: true });
    const state = wallet.get().state;
    expect(state.status).toBe("ready");
    expect(state.status === "ready" && state.account.address).toBe("CWALLET");
    expect(registerPasskey).toHaveBeenCalledWith({ address: "CWALLET", credentialId: "cred-1", publicKey });
  });
});

describe("wallet: the account", () => {
  const calls = createCalls(CONTRACTS, "CDW5MWWFQCJ22QLCSHRYL4QDEAFEMOOKEPYO6BMYHS33BDIYIOJFBQ3Z");
  const connected = (signAndSubmit: WalletKit["signAndSubmit"]) =>
    ({ contractId: "CWALLET", credentialId: "cred-1", signAndSubmit }) as unknown as WalletKit;

  it("send_rejects_multi_call (and an empty one), before anything is signed", async () => {
    const signAndSubmit = vi.fn();
    const buildTransaction = vi.fn();
    const account = makeAccount(connected(signAndSubmit), { buildTransaction, signChallenge: vi.fn() });
    await expect(account.send([...calls.enlist(), ...calls.faucet()])).rejects.toThrow(/exactly one call/);
    await expect(account.send([])).rejects.toThrow(/exactly one call/);
    expect(buildTransaction).not.toHaveBeenCalled();
    expect(signAndSubmit).not.toHaveBeenCalled();
  });

  it("send resolves the hash and the ledger as blockNumber", async () => {
    const tx = { built: true };
    const signAndSubmit = vi.fn(async () => ({ success: true as const, hash: "ab".repeat(32), ledger: 123_456 }));
    const buildTransaction = vi.fn(async () => tx as never);
    const account = makeAccount(connected(signAndSubmit), { buildTransaction, signChallenge: vi.fn() });
    const [enlist] = calls.enlist();
    await expect(account.send([enlist!])).resolves.toEqual({ hash: "ab".repeat(32), blockNumber: 123_456n });
    expect(buildTransaction).toHaveBeenCalledWith(enlist);
    expect(signAndSubmit).toHaveBeenCalledWith(tx);
  });

  it("a failed send carries the contract it called, so the error is read on that contract", async () => {
    const error = new Error("Transaction simulation failed: HostError: Error(Contract, #10)");
    const account = makeAccount(connected(vi.fn(async () => ({ success: false as const, error: error as never }))), {
      buildTransaction: vi.fn(async () => ({}) as never),
      signChallenge: vi.fn(),
    });
    const [claim] = calls.faucet();
    const thrown = await account.send([claim!]).catch((e: unknown) => e);
    expect(thrown).toMatchObject({ contractId: CONTRACTS.practiceFaucet });
    expect(friendlyError(thrown)).toBe("Practice gold is on cooldown. You can claim more in about an hour.");
  });

  it("signMessage returns the WebAuthn assertion over sha256(message), as JSON", async () => {
    const assertion = { id: "cred-1", rawId: "cred-1", type: "public-key", response: { clientDataJSON: "e30", authenticatorData: "AA", signature: "AA" } };
    const signChallenge = vi.fn(async () => assertion);
    const account = makeAccount(connected(vi.fn()), { buildTransaction: vi.fn(), signChallenge });
    const signed = await account.signMessage("jagomoko: set my character name");
    expect(JSON.parse(signed)).toEqual(assertion);
    expect(signChallenge).toHaveBeenCalledWith("cred-1", hash(new TextEncoder().encode("jagomoko: set my character name")));
  });
});
