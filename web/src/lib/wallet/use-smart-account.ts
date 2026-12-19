"use client";

import * as React from "react";
import { browserSupportsWebAuthn, startAuthentication, startRegistration } from "@simplewebauthn/browser";
import { contract, hash } from "@stellar/stellar-sdk";
import { LocalStorageAdapter, SmartAccountKit, type StorageAdapter, type TransactionResult } from "smart-account-kit";
import type { Call } from "../chain/calls";
import { NETWORK_PASSPHRASE, RPC_URL } from "../chain/config";
import { FriendlyError, friendlyError } from "../chain/errors";
import { ACCOUNT_WASM_HASH, INDEXER_URL, RELAYER_URL, toBase64Url, WEBAUTHN_VERIFIER_ADDRESS } from "./kit-config";

/**
 * The viewer's wallet: a passkey smart account (smart-account-kit, OpenZeppelin stellar-accounts
 * v0.8.0). The passkey signs; /api/relay hands the signed call to OpenZeppelin Channels, which pays the
 * fee, so a viewer never holds XLM for fees and never sees one. The session (which passkey, which
 * account) is kept in localStorage by the kit, so a reload reconnects without a prompt.
 */
export interface ViewerAccount {
  /** the smart account's address (C…): this is the viewer's identity in the game */
  address: string;
  /** submits ONE invocation (see lib/chain/calls) and resolves once it is in a ledger (`blockNumber` is the ledger) */
  send: (calls: Call[]) => Promise<{ hash: string; blockNumber: bigint }>;
  /** a WebAuthn assertion (JSON, base64url fields) over sha256(message), for /api/profile */
  signMessage: (message: string) => Promise<string>;
}

export type AccountStatus =
  | { status: "off" }
  | { status: "starting" }
  | { status: "ready"; account: ViewerAccount }
  | { status: "error"; message: string };

export type WalletResult = { ok: true } | { ok: false; error: string };

/** What the wallet uses of smart-account-kit (the real SmartAccountKit in the browser). */
export type WalletKit = Pick<SmartAccountKit, "createWallet" | "connectWallet" | "disconnect" | "signAndSubmit" | "contractId" | "credentialId">;

export interface WalletDeps {
  kit: () => WalletKit;
  /** false in a browser without WebAuthn (or on the server) */
  webauthnSupported: () => boolean;
  /** simulates one call, ready for the kit to sign (an AssembledTransaction) */
  buildTransaction: (call: Call) => Promise<Parameters<WalletKit["signAndSubmit"]>[0]>;
  /** a WebAuthn assertion by this credential over `challenge` */
  signChallenge: (credentialId: string, challenge: Uint8Array) => Promise<unknown>;
  /** tells /api/profile which passkey belongs to the account, so it can check name signatures */
  registerPasskey: (p: { address: string; credentialId: string; publicKey: Uint8Array }) => Promise<void>;
}

const NO_PASSKEYS = "This browser can't use passkeys. Try Chrome, Safari or Edge.";
const APP_NAME = "jagomoko";
const PASSKEY_USER = "jagomoko player";

/** Sends one call from the connected account. Exported for tests. */
export function makeAccount(kit: WalletKit, deps: Pick<WalletDeps, "buildTransaction" | "signChallenge">): ViewerAccount {
  const address = kit.contractId;
  const credentialId = kit.credentialId;
  if (!address || !credentialId) throw new Error("The wallet is not connected.");
  return {
    address,
    async send(calls) {
      // one Soroban transaction is one invocation, and the relay only pays for that shape
      if (calls.length !== 1) throw new Error(`send() takes exactly one call, got ${calls.length}`);
      const [call] = calls as [Call];
      let result: TransactionResult;
      try {
        result = await kit.signAndSubmit(await deps.buildTransaction(call));
      } catch (error) {
        throw tagged(error, call.contract);
      }
      if (!result.success) throw tagged(result.error, call.contract);
      return { hash: result.hash, blockNumber: BigInt(result.ledger ?? 0) };
    },
    async signMessage(message) {
      const challenge = hash(new TextEncoder().encode(message));
      return JSON.stringify(await deps.signChallenge(credentialId, challenge));
    },
  };
}

/** friendlyError reads `contractId` when the failure text names no contract (it prefers the one in the text). */
function tagged(error: unknown, contractId: string): unknown {
  if (error && typeof error === "object") return Object.assign(error, { contractId });
  return Object.assign(new Error(String(error)), { contractId });
}

export interface WalletSnapshot {
  state: AccountStatus;
  /** the last create/connect failure, already a sentence (cleared on the next attempt) */
  error: string | null;
}

/**
 * The wallet's state machine, outside React so it can be tested. Every path out of "starting" lands on
 * "ready" or back on "off" (with `error` set): a cancelled passkey or a browser without WebAuthn leaves
 * the viewer where they can simply try again.
 */
export function createWalletController(deps: WalletDeps) {
  let snapshot: WalletSnapshot = { state: { status: "off" }, error: null };
  const listeners = new Set<() => void>();
  let attempt = 0;

  const set = (next: WalletSnapshot) => {
    snapshot = next;
    for (const l of listeners) l();
  };

  /** Runs one connect/create attempt; a newer attempt wins over an older one that finishes late. */
  async function run(start: (kit: WalletKit) => Promise<{ address: string; credentialId: string; publicKey?: Uint8Array } | null | string>): Promise<WalletResult> {
    const mine = ++attempt;
    if (!deps.webauthnSupported()) {
      set({ state: { status: "off" }, error: NO_PASSKEYS });
      return { ok: false, error: NO_PASSKEYS };
    }
    set({ state: { status: "starting" }, error: null });
    try {
      const kit = deps.kit();
      const outcome = await start(kit);
      if (mine !== attempt) return { ok: false, error: "Superseded." };
      if (outcome === null || typeof outcome === "string") {
        const error = outcome ?? null;
        set({ state: { status: "off" }, error });
        return error ? { ok: false, error } : { ok: true };
      }
      const account = makeAccount(kit, deps);
      set({ state: { status: "ready", account }, error: null });
      if (outcome.publicKey) {
        // best effort: without it only name changes are refused, and the next sign-in registers again
        void deps.registerPasskey({ address: outcome.address, credentialId: outcome.credentialId, publicKey: outcome.publicKey }).catch(() => undefined);
      }
      return { ok: true };
    } catch (error) {
      const message = friendlyError(error);
      if (mine === attempt) set({ state: { status: "off" }, error: message });
      return { ok: false, error: message };
    }
  }

  return {
    get: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },

    /** On page load: reconnects the stored session, never prompts. Off when there is none. */
    restore(): Promise<WalletResult> {
      if (!deps.webauthnSupported()) return Promise.resolve({ ok: true });
      return run(async (kit) => {
        const restored = await kit.connectWallet();
        return restored ? { address: restored.contractId, credentialId: restored.credentialId, publicKey: restored.credential?.publicKey } : null;
      });
    },

    /** "Create with passkey": a new passkey and its wallet, deployed through the relay. */
    create(name?: string): Promise<WalletResult> {
      return run(async (kit) => {
        const created = await kit.createWallet(APP_NAME, name?.trim() || PASSKEY_USER, { autoSubmit: true });
        if (!created.submitResult?.success) {
          return created.submitResult ? friendlyError(created.submitResult.error) : "We couldn't create your account. Try again.";
        }
        return { address: created.contractId, credentialId: created.credentialId, publicKey: created.publicKey };
      });
    },

    /** "Sign in with passkey": the stored session, else the passkey the viewer picks. */
    connect(): Promise<WalletResult> {
      return run(async (kit) => {
        const connected = await kit.connectWallet({ prompt: true });
        if (!connected) return "We couldn't find an account for that passkey.";
        return { address: connected.contractId, credentialId: connected.credentialId, publicKey: connected.credential?.publicKey };
      });
    },

    async disconnect(): Promise<void> {
      attempt++;
      set({ state: { status: "off" }, error: null });
      try {
        await deps.kit().disconnect();
      } catch {
        // the session is gone from this page either way
      }
    },
  };
}

export type WalletController = ReturnType<typeof createWalletController>;

// ---- the browser wiring ---------------------------------------------------------------------------------

/** Tells /api/profile which passkey signs for this account (trust on first use, see profile-routes). */
async function registerPasskey(p: { address: string; credentialId: string; publicKey: Uint8Array }) {
  await fetch("/api/profile/passkey", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ address: p.address, credentialId: p.credentialId, publicKey: toBase64Url(p.publicKey) }),
    cache: "no-store",
  });
}

function browserDeps(storage: StorageAdapter = new LocalStorageAdapter()): WalletDeps {
  let kit: SmartAccountKit | undefined;
  return {
    kit: () =>
      (kit ??= new SmartAccountKit({
        rpcUrl: RPC_URL,
        networkPassphrase: NETWORK_PASSPHRASE,
        accountWasmHash: ACCOUNT_WASM_HASH,
        webauthnVerifierAddress: WEBAUTHN_VERIFIER_ADDRESS,
        relayerUrl: RELAYER_URL,
        indexerUrl: INDEXER_URL,
        rpName: APP_NAME,
        storage,
        // a viewer stays signed in for 30 days on this device
        sessionExpiryMs: 30 * 24 * 60 * 60_000,
        webAuthn: { startRegistration, startAuthentication },
      })),
    webauthnSupported: () => typeof window !== "undefined" && browserSupportsWebAuthn(),
    buildTransaction: (call) =>
      contract.AssembledTransaction.build({
        contractId: call.contract,
        method: call.method,
        args: call.args,
        networkPassphrase: NETWORK_PASSPHRASE,
        rpcUrl: RPC_URL,
        parseResultXdr: (v) => v,
      }),
    signChallenge: (credentialId, challenge) =>
      startAuthentication({
        optionsJSON: {
          challenge: toBase64Url(challenge),
          rpId: window.location.hostname,
          allowCredentials: [{ id: credentialId, type: "public-key" }],
          userVerification: "required",
          timeout: 60_000,
        },
      }),
    registerPasskey,
  };
}

let controller: WalletController | undefined;
let restoring: Promise<WalletResult> | undefined;

/** One wallet per page, created in the browser on first use. */
function wallet(): WalletController {
  controller ??= createWalletController(browserDeps());
  return controller;
}

const OFF_SNAPSHOT: WalletSnapshot = { state: { status: "off" }, error: null };

export function useSmartAccount() {
  const subscribe = React.useCallback((listener: () => void) => wallet().subscribe(listener), []);
  const snapshot = React.useSyncExternalStore(subscribe, () => wallet().get(), () => OFF_SNAPSHOT);
  const stateRef = React.useRef(snapshot.state);
  stateRef.current = snapshot.state;

  // reconnect a stored session once per page, silently
  React.useEffect(() => {
    restoring ??= wallet().restore();
  }, []);

  /** Waits (up to `timeoutMs`) for the account to finish starting, so a tap right after sign-in just works. */
  const whenReady = React.useCallback(async (timeoutMs = 30_000): Promise<ViewerAccount> => {
    const started = Date.now();
    while (Date.now() - started < timeoutMs) {
      const s = wallet().get().state;
      if (s.status === "ready") return s.account;
      if (s.status === "error") throw new FriendlyError(s.message);
      if (s.status === "off") throw new FriendlyError("Sign in first.");
      await new Promise((resolve) => setTimeout(resolve, 120));
    }
    throw new FriendlyError("Your account is still starting. Try again in a moment.");
  }, []);

  const create = React.useCallback((name?: string) => wallet().create(name), []);
  const connect = React.useCallback(() => wallet().connect(), []);
  const disconnect = React.useCallback(() => wallet().disconnect(), []);

  return { state: snapshot.state, error: snapshot.error, whenReady, create, connect, disconnect };
}
