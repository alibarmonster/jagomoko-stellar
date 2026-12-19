/** Small request helpers shared by the /api routes. */

/** Largest request body a route reads. */
export const MAX_BODY_BYTES = 64 * 1024;

/** Reads the body with a size cap. Returns null when it is too large. */
export async function readBody(request: Request, maxBytes = MAX_BODY_BYTES): Promise<string | null> {
  const declared = Number(request.headers.get("content-length") ?? 0);
  if (declared > maxBytes) return null;
  const text = await request.text();
  return new TextEncoder().encode(text).length > maxBytes ? null : text;
}

export function bearerToken(request: Request): string | null {
  const header = request.headers.get("authorization");
  const match = header ? /^Bearer\s+(\S+)$/i.exec(header) : null;
  return match?.[1] ?? null;
}

type Env = Readonly<Record<string, string | undefined>>;

/**
 * Whether a proxy we trust sits in front of this server and writes x-forwarded-for: TRUST_PROXY=true,
 * or by default on Vercel (whose edge overwrites the header with the visitor's address).
 */
export function trustsProxy(env: Env = process.env): boolean {
  const flag = env.TRUST_PROXY?.trim().toLowerCase();
  if (flag) return flag === "true" || flag === "1";
  return Boolean(env.VERCEL);
}

/** The bucket for requests whose sender we cannot tell apart. */
const SHARED_KEY = "shared";

/**
 * Who a request counts against for the per-visitor limits. Behind a trusted proxy: the last
 * x-forwarded-for hop, the one that proxy added (anything before it is whatever the client sent).
 * Otherwise the header is the client's own word and could be rotated to dodge the limits, and a route
 * handler sees no socket address, so every request shares one bucket.
 */
export function clientKey(request: Request, env: Env = process.env): string {
  if (!trustsProxy(env)) return SHARED_KEY;
  return request.headers.get("x-forwarded-for")?.split(",").at(-1)?.trim() || SHARED_KEY;
}
