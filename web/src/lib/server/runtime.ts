import { rpc } from "@stellar/stellar-sdk";
import type { BlockStamp } from "../data/status";
import { NETWORK_PASSPHRASE, RPC_URL } from "../chain/config";
import { handleTaken, indexerConfigured } from "../data/indexer";
import type { OverlayDeps } from "./overlay-routes";
import type { ProfileDeps } from "./profile-routes";
import { passkeyStore, verifyProfileSignature, walletPasskeySigners } from "./passkeys";
import { profileStore } from "./profiles";
import { OverlayTestQueue, RedisTestQueue } from "./overlay-tests";
import { kvConfigured } from "./kv";
import { RateLimiter } from "./ratelimit";
import type { RelayContext } from "./relay-proxy";

/**
 * Server-only wiring for the /api routes: environment, limiters and the upstream calls. Secrets are
 * read here and nowhere else, and never leave the server.
 */

type Limiters = {
  data?: RateLimiter;
  quotes?: RateLimiter;
  passkeyRegistrations?: RateLimiter;
  relayClient?: RateLimiter;
  relayAccount?: RateLimiter;
  relayDeploys?: RateLimiter;
  profileWrites?: RateLimiter;
  profileReads?: RateLimiter;
};
// kept on globalThis so a dev-server hot reload does not reset everyone's budget
const g = globalThis as typeof globalThis & { __jagomokoLimiters?: Limiters; __jagomokoOverlay?: Omit<OverlayDeps, "now"> };
function limiters(): Limiters {
  g.__jagomokoLimiters ??= {};
  return g.__jagomokoLimiters;
}

let server: rpc.Server | undefined;
const rpcServer = () => (server ??= new rpc.Server(RPC_URL));

// The newest ledger is shared for 2 s (screens poll the status often); an old ledger's time never changes.
const head: { at: number; value: BlockStamp | null } = { at: 0, value: null };
const stamps = new Map<number, BlockStamp>();

/**
 * A ledger's sequence and close time ("latest" for the newest), or null when the network can't be read
 * (or the ledger is older than the RPC keeps, about 7 days). Never throws.
 */
async function readBlock(block: "latest" | number): Promise<BlockStamp | null> {
  if (block === "latest" && head.value && Date.now() - head.at < 2_000) return head.value;
  if (block !== "latest" && stamps.has(block)) return stamps.get(block)!;
  try {
    let stamp: BlockStamp | null;
    if (block === "latest") {
      const latest = await rpcServer().getLatestLedger();
      stamp = { number: latest.sequence, timestamp: Number(latest.closeTime) };
    } else {
      const found = (await rpcServer().getLedgers({ startLedger: block, pagination: { limit: 1 } })).ledgers[0];
      stamp = found && found.sequence === block ? { number: found.sequence, timestamp: Number(found.ledgerCloseTime) } : null;
    }
    if (!stamp || !Number.isFinite(stamp.timestamp)) return null;
    if (block === "latest") Object.assign(head, { at: Date.now(), value: stamp });
    else {
      if (stamps.size > 64) stamps.clear();
      stamps.set(block, stamp);
    }
    return stamp;
  } catch {
    return null;
  }
}

/** Ledger reads for /api/indexer/status, to tell how far behind the network the live record is. */
export function blockReader(): (block: "latest" | number) => Promise<BlockStamp | null> {
  return readBlock;
}

/** The test-alert queue and its limiters for /api/overlay/test. Kept on globalThis like the limiters above. */
export function overlayDeps(): OverlayDeps {
  const o = (g.__jagomokoOverlay ??= {
    // serverless (several instances): the button and the overlay share the queue through Redis
    queue: kvConfigured() ? new RedisTestQueue() : new OverlayTestQueue(),
    byClient: new RateLimiter(300, 60_000), // the overlay polls every 2 s, so this leaves room for a few scenes
    byKey: new RateLimiter(20, 60_000), // test alerts sent per overlay key per minute
  });
  return o;
}

/** The origins a passkey may have signed on: the one this request came to, and the public site address. */
function siteOrigins(request: Request): string[] {
  const origins = new Set([new URL(request.url).origin]);
  try {
    if (process.env.NEXT_PUBLIC_SITE_URL) origins.add(new URL(process.env.NEXT_PUBLIC_SITE_URL).origin);
  } catch {
    // not a URL: ignore it
  }
  return [...origins];
}

/**
 * Dependencies for /api/profile (character names, kept off chain). A name change is signed by the
 * account's passkey and checked against the key filed for that account (lib/server/passkeys.ts).
 */
export function profileDeps(request: Request): ProfileDeps {
  const l = limiters();
  l.profileWrites ??= new RateLimiter(10, 60 * 60_000); // name changes, per account per hour
  l.profileReads ??= new RateLimiter(120, 60_000); // name reads, per visitor per minute
  l.passkeyRegistrations ??= new RateLimiter(20, 60 * 60_000); // passkeys filed, per visitor per hour
  const passkeys = passkeyStore();
  const origins = siteOrigins(request);
  return {
    verifySignature: (address, message, signature) =>
      verifyProfileSignature(address, message, signature, { store: passkeys, origins, signers: walletPasskeySigners }),
    isGuildHandle: (key) => (indexerConfigured() ? handleTaken(key) : Promise.resolve(false)),
    store: profileStore(),
    writes: l.profileWrites,
    reads: l.profileReads,
    passkeys,
    walletSigners: walletPasskeySigners,
    registrations: l.passkeyRegistrations,
    network: NETWORK_PASSPHRASE,
  };
}

/** Budgets for /api/relay, whose fees Channels pays for us. */
export function relayLimits(): RelayContext["limits"] {
  const l = limiters();
  l.relayClient ??= new RateLimiter(30, 60_000); // sponsored transactions per visitor per minute
  l.relayAccount ??= new RateLimiter(20, 60_000); // per smart account per minute
  l.relayDeploys ??= new RateLimiter(5, 60 * 60_000); // new passkey wallets per visitor per hour
  return { byClient: l.relayClient, byAccount: l.relayAccount, deploys: l.relayDeploys };
}

/** Per-visitor limiter for /api/tip-quote: each quote is one simulation on the public Soroban RPC. */
export function quoteLimiter(): RateLimiter {
  const l = limiters();
  l.quotes ??= new RateLimiter(60, 60_000); // XLM tip quotes per visitor per minute (the panel waits for typing to pause)
  return l.quotes;
}

/** Per-visitor limiter for the live-data routes. */
export function dataLimiter(): RateLimiter {
  // created on first use so a dev server that hot-reloads keeps working
  const l = limiters();
  l.data ??= new RateLimiter(300, 60_000); // live-data reads (realms, history), per visitor per minute
  return l.data;
}
