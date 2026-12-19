import { ChannelsClient, PluginExecutionError, PluginTransportError } from "@openzeppelin/relayer-plugin-channels";
import type { Contracts } from "../chain/config";
import type { RateLimiter } from "./ratelimit";
import { checkRelayRequest } from "./relay-policy";

/**
 * /api/relay: the fee relay smart-account-kit posts to (its `relayerUrl`). The kit sends
 * `{ func, auth }` (base64 HostFunction and SorobanAuthorizationEntry list, smart-account-kit
 * dist/relayer.js `send`) and reads `{ success: true, data: { hash } }` back, or `{ success: false,
 * error, code }`. In order, this:
 *  1. reads only `func` and `auth` (a signed envelope, `{ xdr }`, is refused: the kit only sends one
 *     for a custom deployer, which we do not use);
 *  2. checks them against the relay policy (lib/server/relay-policy.ts): 400 for bad XDR, 403 otherwise;
 *  3. rate-limits by client, by each authorizing account, and wallet deploys by client;
 *  4. submits through OpenZeppelin Channels with the server's API key. Channels sources the transaction
 *     from one of its channel accounts and pays the fee.
 * The key is read from the environment here and nowhere else; it is never logged, echoed or sent
 * anywhere but Channels, and no header from the browser is forwarded.
 */

export interface RelayEnv {
  CHANNELS_BASE_URL?: string;
  CHANNELS_API_KEY?: string;
}

export interface RelayContext {
  /** the client's rate-limit key (lib/server/jsonrpc.ts clientKey) */
  ip: string;
  contracts: Contracts;
  limits: {
    /** relay requests per client */
    byClient: RateLimiter;
    /** relay requests per authorizing account (the viewer's smart account) */
    byAccount: RateLimiter;
    /** new wallets per client */
    deploys: RateLimiter;
  };
}

export const DEFAULT_CHANNELS_BASE_URL = "https://channels.openzeppelin.com/testnet";
/** Channels waits for the ledger before it answers; leave room under the route's 60 s. */
const CHANNELS_TIMEOUT_MS = 55_000;
const MAX_FUNC_CHARS = 32_768;
const MAX_AUTH_CHARS = 16_384;
const MAX_AUTH_ENTRIES = 8;
const MAX_MESSAGE_CHARS = 2_000;

type Failure = { status: number; code: string; error: string; headers?: HeadersInit };

const json = (status: number, body: unknown, headers: HeadersInit = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store", ...headers } });
const failure = (f: Failure) => json(f.status, { success: false, code: f.code, error: f.error }, f.headers);

function parseBody(body: unknown): { func: string; auth: string[] } | Failure {
  if (body && typeof body === "object" && !Array.isArray(body)) {
    const { func, auth, xdr } = body as Record<string, unknown>;
    if (xdr !== undefined && func === undefined) {
      return { status: 403, code: "POLICY_REJECTED", error: "Not covered by the relay: only { func, auth } submissions are relayed" };
    }
    const authOk = Array.isArray(auth) && auth.length <= MAX_AUTH_ENTRIES && auth.every((a) => typeof a === "string" && a.length <= MAX_AUTH_CHARS);
    if (typeof func === "string" && func.length <= MAX_FUNC_CHARS && authOk) return { func, auth: auth as string[] };
  }
  return { status: 400, code: "INVALID_PARAMS", error: "Send { func, auth } as base64 XDR" };
}

/** Removes the key, if a message ever carried it, and keeps the message one bounded line. */
function scrub(message: string, key: string): string {
  const clean = key ? message.split(key).join("[redacted]") : message;
  return clean.replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, " ").slice(0, MAX_MESSAGE_CHARS);
}

/**
 * What a Channels failure becomes. Contract and simulation failures pass their text through (the
 * browser's friendlyError names the contract error from it); a rejected key or a transport problem
 * becomes a fixed message, since those can carry details about our side.
 */
function channelsFailure(error: unknown, key: string): Failure {
  if (error instanceof PluginExecutionError) {
    const details = error.errorDetails as { code?: unknown } | undefined;
    const code = typeof details?.code === "string" ? details.code : "CHANNELS_FAILED";
    if (code === "UNAUTHORIZED" || code === "API_KEY_REQUIRED") {
      return { status: 503, code: "RELAY_UNAUTHORIZED", error: "The fee relay refused this server's credentials" };
    }
    const status = code === "FEE_LIMIT_EXCEEDED" || code === "POOL_CAPACITY" ? 503 : code === "WAIT_TIMEOUT" ? 504 : 400;
    return { status, code, error: scrub(error.message, key) };
  }
  if (error instanceof PluginTransportError) {
    if (error.statusCode === 401 || error.statusCode === 403) {
      return { status: 503, code: "RELAY_UNAUTHORIZED", error: "The fee relay refused this server's credentials" };
    }
    if (error.statusCode === 429) return { status: 429, code: "RATE_LIMITED", error: "Rate limit exceeded at the fee relay" };
    return { status: 502, code: "RELAY_UNAVAILABLE", error: "The fee relay is unavailable right now" };
  }
  console.error("relay: unexpected Channels failure:", scrub(error instanceof Error ? error.message : String(error), key));
  return { status: 502, code: "RELAY_FAILED", error: "The fee relay failed" };
}

/** Whether this server can relay at all (a Channels API key is set). Says nothing about the key itself. */
export function relayConfigured(env: RelayEnv): boolean {
  return (env.CHANNELS_API_KEY?.trim() ?? "") !== "";
}

export async function relay(body: unknown, env: RelayEnv, ctx: RelayContext): Promise<Response> {
  const parsed = parseBody(body);
  if ("status" in parsed) return failure(parsed);

  const verdict = checkRelayRequest(parsed.func, parsed.auth, ctx.contracts);
  if (!verdict.ok) {
    return failure(
      verdict.status === 400
        ? { status: 400, code: "INVALID_XDR", error: verdict.reason }
        : { status: 403, code: "POLICY_REJECTED", error: `Not covered by the relay: ${verdict.reason}` },
    );
  }

  const limited = (hit: { ok: boolean; retryAfterSeconds: number }, error: string) =>
    hit.ok ? null : failure({ status: 429, code: "RATE_LIMITED", error, headers: { "retry-after": String(hit.retryAfterSeconds) } });
  const slow =
    limited(ctx.limits.byClient.take(ctx.ip), "Rate limit exceeded") ??
    verdict.accounts.map((a) => limited(ctx.limits.byAccount.take(a), "Rate limit exceeded for this account")).find(Boolean) ??
    (verdict.deploy ? limited(ctx.limits.deploys.take(ctx.ip), "Rate limit exceeded for new accounts") : null);
  if (slow) return slow;

  const apiKey = env.CHANNELS_API_KEY?.trim() ?? "";
  if (!relayConfigured(env)) {
    return failure({ status: 503, code: "RELAY_NOT_CONFIGURED", error: "The fee relay is not configured on this server (CHANNELS_API_KEY is not set)" });
  }

  try {
    const client = new ChannelsClient({ baseUrl: env.CHANNELS_BASE_URL?.trim() || DEFAULT_CHANNELS_BASE_URL, apiKey, timeout: CHANNELS_TIMEOUT_MS });
    const result = await client.submitSorobanTransaction({ func: parsed.func, auth: parsed.auth });
    if (!result.hash || !/^[0-9a-f]{64}$/i.test(result.hash)) {
      return failure({ status: 502, code: "RELAY_FAILED", error: "The fee relay returned no transaction hash" });
    }
    return json(200, { success: true, data: { transactionId: result.transactionId, hash: result.hash, status: result.status } });
  } catch (error) {
    return failure(channelsFailure(error, apiKey));
  }
}
