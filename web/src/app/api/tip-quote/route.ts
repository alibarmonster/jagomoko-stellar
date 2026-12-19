import { handleTipQuote } from "@/lib/server/tip-routes";
import { dataLimiter } from "@/lib/server/runtime";

// What a tip in another asset is worth before it is sent. See lib/server/tip-routes.ts.
export const runtime = "nodejs";
export const dynamic = "force-dynamic";

export async function GET(request: Request) {
  return handleTipQuote(request, dataLimiter());
}
