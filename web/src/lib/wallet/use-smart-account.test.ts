import { describe, expect, it, vi } from "vitest";
import { hash } from "@stellar/stellar-sdk";
import { MemoryStorage, SmartAccountKit } from "smart-account-kit";
import { createCalls } from "../chain/calls";
import { CONTRACTS, NETWORK_PASSPHRASE, RPC_URL } from "../chain/config";
import { friendlyError, RELAY_OFF } from "../chain/errors";
import { ACCOUNT_WASM_HASH, RELAYER_URL, WEBAUTHN_VERIFIER_ADDRESS } from "./kit-config";
import { createWalletController, makeAccount, prefetchRelayStatus, type WalletDeps, type WalletKit } from "./use-smart-account";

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

function setup(
  opts: { supported?: boolean; relay?: () => Promise<boolean>; registration?: () => Promise<never>; authentication?: () => Promise<never> } = {},
) {
  const webAuthn = {
    startRegistration: vi.fn(opts.registration ?? (() => Promise.reject(cancelled()))),
    startAuthentication: vi.fn(opts.authentication ?? (() => Promise.reject(cancelled()))),
  };
  const kit = realKit(webAuthn);
  const deps: WalletDeps = {
    kit: () => kit,
    webauthnSupported: () => opts.supported ?? true,
    relayConfigured: vi.fn(opts.relay ?? (async () => true)),
    buildTransaction: vi.fn(),
    signChallenge: vi.fn(),
    registerPasskey: vi.fn(async () => {}),
    recordDeploy: vi.fn(async () => {}),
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

  it("a failed relay submission leaves the viewer off with the reason, never stuck starting", async () => {
    const { kit } = stubKit({ send: async () => ({ success: false, error: "Transaction fee (9 stroops) exceeds remaining budget (1 stroops)." }) });
    const wallet = createWalletController(stubDeps(kit));
    await expect(wallet.create("Alice")).resolves.toEqual({ ok: false, error: "We couldn't cover the network fee just now. Try again in a moment." });
    expect(kit.createWallet).toHaveBeenCalledWith("jagomoko", "Alice", { autoSubmit: false });
    expect(wallet.get().state).toEqual({ status: "off" });
  });

  it("files the passkey before the deploy is sent (while the credential id is still private), then deploys and connects", async () => {
    const { kit, events } = stubKit();
    const deps = stubDeps(kit, events);
    const wallet = createWalletController(deps);
    await expect(wallet.create()).resolves.toEqual({ ok: true });
    const state = wallet.get().state;
    expect(state.status === "ready" && state.account.address).toBe(WALLET);
    await vi.waitFor(() => expect(events.filter((e) => e === "register")).toHaveLength(2));
    // filed first, then the relay sends the deploy, the ledger is recorded, and the kit connects without a prompt
    expect(events).toEqual(["createWallet", "register", "send", "recordDeploy", "connectWallet", "register"]);
    expect(deps.registerPasskey).toHaveBeenCalledWith(IDENTITY);
    expect(kit.relayer!.send).toHaveBeenCalledWith("FUNC", ["AUTH"]);
    expect(deps.recordDeploy).toHaveBeenCalledWith("cred-1", HASH);
    expect(kit.connectWallet).toHaveBeenCalledWith({ credentialId: "cred-1", contractId: WALLET });
  });

  it("a failed registration does not stop the deploy, and signing a name links the passkey first", async () => {
    const { kit, events } = stubKit();
    const deps = stubDeps(kit, events);
    let failures = 2; // the filing before the deploy and the one after it
    vi.mocked(deps.registerPasskey).mockImplementation(async () => {
      events.push("register");
      if (failures-- > 0) throw new Error("409 This account already has a passkey on file.");
    });
    const wallet = createWalletController(deps);
    await expect(wallet.create()).resolves.toEqual({ ok: true });
    const state = wallet.get().state;
    if (state.status !== "ready") throw new Error("not ready");
    await vi.waitFor(() => expect(events.filter((e) => e === "register")).toHaveLength(2));
    await state.account.signMessage("hello");
    expect(events.filter((e) => e === "register")).toHaveLength(3);
    expect(deps.signChallenge).toHaveBeenCalledTimes(1);
  });

  it("says so when the passkey can't be linked, instead of signing a name the server will refuse", async () => {
    const { kit, events } = stubKit();
    const deps = stubDeps(kit, events);
    vi.mocked(deps.registerPasskey).mockRejectedValue(new TypeError("Failed to fetch"));
    const wallet = createWalletController(deps);
    await wallet.create();
    const state = wallet.get().state;
    if (state.status !== "ready") throw new Error("not ready");
    await expect(state.account.signMessage("hello")).rejects.toThrow("We couldn't link your passkey to your account just now. Try again in a moment.");
    expect(deps.signChallenge).not.toHaveBeenCalled();
  });
});

const WALLET = "CDW5MWWFQCJ22QLCSHRYL4QDEAFEMOOKEPYO6BMYHS33BDIYIOJFBQ3Z";
const HASH = "ab".repeat(32);
const PUBLIC_KEY = new Uint8Array(65).fill(4);
const IDENTITY = { address: WALLET, credentialId: "cred-1", publicKey: PUBLIC_KEY };

/** A kit stand-in for the create flow: the relay (Channels behind it) and the chain are what it fakes. */
function stubKit(opts: { send?: () => Promise<{ success: boolean; hash?: string; error?: string; errorCode?: string }> } = {}) {
  const events: string[] = [];
  const kit = {
    contractId: undefined as string | undefined,
    credentialId: undefined as string | undefined,
    createWallet: vi.fn(async () => {
      events.push("createWallet");
      return { contractId: WALLET, credentialId: "cred-1", publicKey: PUBLIC_KEY, relayerPayload: { func: "FUNC", auth: ["AUTH"] } };
    }),
    connectWallet: vi.fn(async () => {
      events.push("connectWallet");
      kit.contractId = WALLET;
      kit.credentialId = "cred-1";
      return { contractId: WALLET, credentialId: "cred-1", credential: { publicKey: PUBLIC_KEY } };
    }),
    relayer: {
      send: vi.fn(async () => {
        events.push("send");
        return opts.send ? opts.send() : { success: true, hash: HASH };
      }),
    },
  };
  return { kit: kit as unknown as WalletKit & typeof kit, events };
}

function stubDeps(kit: WalletKit, events: string[] = []): WalletDeps {
  return {
    kit: () => kit,
    webauthnSupported: () => true,
    relayConfigured: vi.fn(async () => true),
    buildTransaction: vi.fn(),
    signChallenge: vi.fn(async () => ({ id: "cred-1" })),
    registerPasskey: vi.fn(async () => {
      events.push("register");
    }),
    recordDeploy: vi.fn(async () => {
      events.push("recordDeploy");
    }),
  };
}

describe("wallet: a server without the fee relay (no CHANNELS_API_KEY)", () => {
  it("create and sign-in say transactions are off, without ever asking for a passkey", async () => {
    const { wallet, webAuthn, deps } = setup({ relay: async () => false });
    await expect(wallet.create()).resolves.toEqual({ ok: false, error: RELAY_OFF });
    await expect(wallet.connect()).resolves.toEqual({ ok: false, error: RELAY_OFF });
    expect(deps.relayConfigured).toHaveBeenCalledTimes(2);
    expect(webAuthn.startRegistration).not.toHaveBeenCalled();
    expect(webAuthn.startAuthentication).not.toHaveBeenCalled();
    expect(wallet.get()).toEqual({ state: { status: "off" }, error: RELAY_OFF });
  });

  it("no wallet is created either", async () => {
    const { kit } = stubKit();
    const deps = { ...stubDeps(kit), relayConfigured: vi.fn(async () => false) };
    const wallet = createWalletController(deps);
    await expect(wallet.create("Alice")).resolves.toEqual({ ok: false, error: RELAY_OFF });
    expect(kit.createWallet).not.toHaveBeenCalled();
    expect(kit.relayer!.send).not.toHaveBeenCalled();
  });

  it("goes ahead when the check itself fails (the relay reports its own error then)", async () => {
    const { wallet, webAuthn } = setup({ relay: () => Promise.reject(new TypeError("Failed to fetch")) });
    await expect(wallet.create()).resolves.toEqual({ ok: false, error: "Cancelled." });
    expect(webAuthn.startRegistration).toHaveBeenCalledTimes(1);
  });

  it("restoring a stored session does not need the relay check", async () => {
    const { wallet, deps } = setup({ relay: async () => false });
    await expect(wallet.restore()).resolves.toEqual({ ok: true });
    expect(deps.relayConfigured).not.toHaveBeenCalled();
  });

  it("a deploy the relay refuses as unconfigured says so, not 'try again'", async () => {
    const { kit } = stubKit({
      send: async () => ({
        success: false,
        error: "The fee relay is not configured on this server (CHANNELS_API_KEY is not set)",
        errorCode: "RELAY_NOT_CONFIGURED",
      }),
    });
    const wallet = createWalletController(stubDeps(kit));
    await expect(wallet.create()).resolves.toEqual({ ok: false, error: RELAY_OFF });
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

describe("prefetchRelayStatus", () => {
  // Safari drops the passkey prompt if the click handler waits on the network first,
  // so the relay status is fetched once up front and the click only reads the settled answer.
  it("fetches once, before any click, and reuses the answer", async () => {
    const fetcher = vi.fn(async () => new Response(JSON.stringify({ configured: false }), { status: 200 }));
    const status = prefetchRelayStatus(fetcher);
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(await status()).toBe(false);
    expect(await status()).toBe(false);
    expect(fetcher).toHaveBeenCalledTimes(1);
  });

  it("treats a failed or unreadable status as on, so the relay answers for itself", async () => {
    expect(await prefetchRelayStatus(vi.fn(async () => { throw new Error("offline"); }))()).toBe(true);
    expect(await prefetchRelayStatus(vi.fn(async () => new Response("nope", { status: 500 })))()).toBe(true);
    expect(await prefetchRelayStatus(vi.fn(async () => new Response("not json", { status: 200 })))()).toBe(true);
  });
});
