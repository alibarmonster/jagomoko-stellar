import { CONTRACTS } from "@/lib/chain/config";
import { clientKey, readBody } from "@/lib/server/jsonrpc";
import { relay, relayConfigured } from "@/lib/server/relay-proxy";
import { relayLimits } from "@/lib/server/runtime";

// The fee relay smart-account-kit posts to. See lib/server/relay-proxy.ts.
export const runtime = "nodejs";
export const dynamic = "force-dynamic";
// Channels answers once the transaction is in a ledger
export const maxDuration = 60;

const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store" } });

/** `{ configured }`: whether transactions can be sent through this server (a Channels key is set). Never the key. */
export async function GET() {
  return json(200, { configured: relayConfigured({ CHANNELS_API_KEY: process.env.CHANNELS_API_KEY }) });
}

export async function POST(request: Request) {
  const text = await readBody(request);
  if (text === null) return json(413, { success: false, code: "INVALID_PARAMS", error: "Request too large" });
  let body: unknown;
  try {
    body = JSON.parse(text);
  } catch {
    return json(400, { success: false, code: "INVALID_PARAMS", error: "Send { func, auth } as JSON" });
  }
  // only the two variables the relay needs, never the whole environment
  const env = { CHANNELS_BASE_URL: process.env.CHANNELS_BASE_URL, CHANNELS_API_KEY: process.env.CHANNELS_API_KEY };
  return relay(body, env, { ip: clientKey(request), contracts: CONTRACTS, limits: relayLimits() });
}
