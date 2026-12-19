import { describe, expect, it } from "vitest";
import { RateLimiter } from "./ratelimit";
import { handleTipQuote } from "./tip-routes";

const get = (path: string, ip = "1.1.1.1") => new Request(`http://localhost${path}`, { headers: { "x-forwarded-for": ip } });

describe("/api/tip-quote", () => {
  it("quotes no asset yet: the cross-chain ETH quote is gone", async () => {
    const res = await handleTipQuote(get("/api/tip-quote?chain=11155111&creator=1&usd=5000000&memo=12"), new RateLimiter(100, 60_000));
    expect(res.status).toBe(404);
    expect(await res.json()).toEqual({ error: "Tips in that asset aren't switched on." });
  });

  it("limits each visitor", async () => {
    const limiter = new RateLimiter(1, 60_000);
    expect((await handleTipQuote(get("/api/tip-quote"), limiter)).status).toBe(404);
    const blocked = await handleTipQuote(get("/api/tip-quote"), limiter);
    expect(blocked.status).toBe(429);
    expect(blocked.headers.get("retry-after")).toMatch(/^\d+$/);
  });
});
