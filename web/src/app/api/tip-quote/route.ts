import { handleTipQuote } from "@/lib/server/tip-routes";
import { quoteLimiter } from "@/lib/server/runtime";

// What an XLM tip is worth in USD before it is sent. See lib/server/tip-routes.ts.
export const runtime = "nodejs";
export const dynamic = "force-dynamic";

export async function GET(request: Request) {
  return handleTipQuote(request, quoteLimiter());
}
