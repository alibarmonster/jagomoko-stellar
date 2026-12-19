import { rpc } from "@stellar/stellar-sdk";
import type { BlockStamp } from "../data/status";
import { NETWORK_PASSPHRASE, RPC_URL } from "../chain/config";
import { handleTaken, indexerConfigured } from "../data/indexer";
import type { OverlayDeps } from "./overlay-routes";
import type { ProfileDeps } from "./profile-routes";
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

/**
 * Dependencies for /api/profile (character names, kept off chain). Sign-in is off until the passkey
 * wallet lands, so no session token or account signature can be checked yet: every write is refused.
 */
export function profileDeps(): ProfileDeps {
  const l = limiters();
  l.profileWrites ??= new RateLimiter(10, 60 * 60_000); // name changes, per user per hour
  l.profileReads ??= new RateLimiter(120, 60_000); // reading your own name, per user per minute
  return {
    verifyToken: async () => Promise.reject(new Error("sign-in is not set up")),
    verifySignature: async () => Promise.reject(new Error("account signatures are not set up")),
    isGuildHandle: (key) => (indexerConfigured() ? handleTaken(key) : Promise.resolve(false)),
    store: profileStore(),
    writes: l.profileWrites,
    reads: l.profileReads,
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

/** Per-visitor limiter for the live-data routes. */
export function dataLimiter(): RateLimiter {
  // created on first use so a dev server that hot-reloads keeps working
  const l = limiters();
  l.data ??= new RateLimiter(300, 60_000); // live-data reads (realms, history), per visitor per minute
  return l.data;
}
