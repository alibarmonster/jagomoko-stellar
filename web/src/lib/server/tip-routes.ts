import { contractErrorName, friendlyError } from "../chain/errors";
import { quoteXlm as readQuote } from "../chain/reads";
import { formatUsd } from "../utils/money";
import { clientKey } from "./jsonrpc";
import type { RateLimiter } from "./ratelimit";

/**
 * GET /api/tip-quote?asset=xlm&amount=<stroops>: what an XLM tip is worth in USD before it is sent.
 * It simulates the SplitVault's `quote_xlm` (the same Reflector price `tip_xlm` will use), so the
 * tip panel can show "≈ $x.xx" and hold the button outside the vault's $1-$100 bounds.
 *
 * 200 `{ asset: "xlm", amount, usd, display }`: `amount` is the stroops asked about, `usd` the USD
 * value with 6 decimals as an integer string, `display` that value for the screen ("$1.50").
 */

export interface TipQuoteDeps {
  quoteXlm: (stroops: bigint) => Promise<bigint>;
}

const json = (body: unknown, status = 200, headers: HeadersInit = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store", ...headers } });
const problem = (status: number, message: string, headers?: HeadersInit) => json({ error: message }, status, headers);

function limited(request: Request, limiter: RateLimiter): Response | null {
  const hit = limiter.take(clientKey(request));
  return hit.ok ? null : problem(429, "Slow down a little.", { "retry-after": String(hit.retryAfterSeconds) });
}

/** A positive whole number of stroops, at most 19 digits (any XLM supply fits; an i128 holds it). */
const STROOPS = /^[1-9]\d{0,18}$/;

/** The vault refuses to price XLM with these; a tip would fail the same way, so the panel says why. */
const ORACLE_DOWN = new Set(["PriceStale", "PriceUnavailable", "BadPrice"]);

export async function handleTipQuote(request: Request, limiter: RateLimiter, deps: TipQuoteDeps = { quoteXlm: readQuote }): Promise<Response> {
  const slow = limited(request, limiter);
  if (slow) return slow;

  const params = new URL(request.url).searchParams;
  if (params.get("asset") !== "xlm") return problem(400, "Only XLM tips are quoted.");
  const amount = params.get("amount") ?? "";
  if (!STROOPS.test(amount)) return problem(400, "The amount has to be a whole number of stroops.");

  try {
    const usd = await deps.quoteXlm(BigInt(amount));
    return json({ asset: "xlm", amount, usd: usd.toString(), display: formatUsd(usd, { cents: "always" }) });
  } catch (error) {
    const name = contractErrorName(error);
    if (name && ORACLE_DOWN.has(name)) return problem(503, friendlyError(error));
    if (name === "Overflow") return problem(400, "That amount is too large.");
    return problem(502, "We couldn't get the XLM price right now. Try again in a moment.");
  }
}
