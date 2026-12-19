import { clientKey } from "./jsonrpc";
import type { RateLimiter } from "./ratelimit";

/**
 * GET /api/tip-quote: what a tip in another asset is worth before it is sent. The EVM version quoted
 * ETH tips from other chains; those are gone. No asset is quoted yet, so every request gets a 404.
 */

const json = (body: unknown, status = 200, headers: HeadersInit = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store", ...headers } });
const problem = (status: number, message: string, headers?: HeadersInit) => json({ error: message }, status, headers);

function limited(request: Request, limiter: RateLimiter): Response | null {
  const hit = limiter.take(clientKey(request));
  return hit.ok ? null : problem(429, "Slow down a little.", { "retry-after": String(hit.retryAfterSeconds) });
}

export async function handleTipQuote(request: Request, limiter: RateLimiter): Promise<Response> {
  const slow = limited(request, limiter);
  if (slow) return slow;
  return problem(404, "Tips in that asset aren't switched on.");
}
