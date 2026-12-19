import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CONTRACTS } from "../chain/config";
import { CONTRACT_ERRORS } from "../chain/spec";
import { RateLimiter } from "./ratelimit";
import { handleTipQuote } from "./tip-routes";

// these routes run behind a proxy that writes x-forwarded-for (Vercel, or TRUST_PROXY=true): that is
// how visitors are told apart (lib/server/jsonrpc.ts clientKey)
beforeEach(() => {
  vi.stubEnv("TRUST_PROXY", "true");
});
afterEach(() => {
  vi.unstubAllEnvs();
});

const get = (path: string, ip = "1.1.1.1") => new Request(`http://localhost${path}`, { headers: { "x-forwarded-for": ip } });
const roomy = () => new RateLimiter(100, 60_000);

/** What a failed quote_xlm simulation throws (see lib/chain/reads.ts): the host error, tagged with the vault. */
function vaultError(name: string): Error {
  const code = Object.entries(CONTRACT_ERRORS.vault).find(([, n]) => n === name)?.[0];
  if (!code) throw new Error(`no vault error ${name}`);
  return Object.assign(new Error(`HostError: Error(Contract, #${code})`), { contractId: CONTRACTS.vault });
}

describe("/api/tip-quote", () => {
  it("quote_xlm_returns_usd", async () => {
    const quoteXlm = vi.fn(async (stroops: bigint) => (stroops === 125_000_000n ? 1_503_938n : 0n));
    const res = await handleTipQuote(get("/api/tip-quote?asset=xlm&amount=125000000"), roomy(), { quoteXlm });
    expect(res.status).toBe(200);
    expect(res.headers.get("cache-control")).toBe("no-store");
    expect(await res.json()).toEqual({ asset: "xlm", amount: "125000000", usd: "1503938", display: "$1.50" });
    expect(quoteXlm).toHaveBeenCalledWith(125_000_000n);
  });

  it("rejects_non_numeric_amount", async () => {
    const quoteXlm = vi.fn(async () => 1n);
    const bad = ["", "abc", "1.5", "-5", "0", "007", "1e9", " 5", "5 ", "0x10", "١٢", "9".repeat(20)];
    for (const amount of bad) {
      const res = await handleTipQuote(get(`/api/tip-quote?asset=xlm&amount=${encodeURIComponent(amount)}`), roomy(), { quoteXlm });
      expect(res.status, JSON.stringify(amount)).toBe(400);
      expect(await res.json()).toEqual({ error: "The amount has to be a whole number of stroops." });
    }
    expect((await handleTipQuote(get("/api/tip-quote?asset=xlm"), roomy(), { quoteXlm })).status).toBe(400);
    expect(quoteXlm).not.toHaveBeenCalled();
  });

  it("quotes only XLM: any other asset, or none, is a bad request", async () => {
    const quoteXlm = vi.fn(async () => 1n);
    for (const q of ["", "?amount=5", "?asset=usdc&amount=5", "?asset=eth&amount=5", "?asset=XLMX&amount=5"]) {
      const res = await handleTipQuote(get(`/api/tip-quote${q}`), roomy(), { quoteXlm });
      expect(res.status, q).toBe(400);
      expect(await res.json()).toEqual({ error: "Only XLM tips are quoted." });
    }
    expect(quoteXlm).not.toHaveBeenCalled();
  });

  it("accepts the largest amount it allows (19 digits)", async () => {
    const quoteXlm = vi.fn(async () => 5n);
    const res = await handleTipQuote(get(`/api/tip-quote?asset=xlm&amount=${"9".repeat(19)}`), roomy(), { quoteXlm });
    expect(res.status).toBe(200);
    expect(quoteXlm).toHaveBeenCalledWith(BigInt("9".repeat(19)));
  });

  it("turns a stale, missing or bad oracle price into a 503 with a plain sentence", async () => {
    const cases: [string, RegExp][] = [
      ["PriceStale", /out of date/],
      ["PriceUnavailable", /no XLM price/],
      ["BadPrice", /looks wrong/],
    ];
    for (const [name, sentence] of cases) {
      const res = await handleTipQuote(get("/api/tip-quote?asset=xlm&amount=10"), roomy(), { quoteXlm: () => Promise.reject(vaultError(name)) });
      expect(res.status, name).toBe(503);
      const body = (await res.json()) as { error: string };
      expect(body.error).toMatch(sentence);
      expect(body.error).not.toMatch(/HostError|Error\(|#\d/);
    }
  });

  it("says an amount too big to price is a bad request", async () => {
    const overflow = Object.assign(new Error("HostError: Error(Contract, #2)"), { contractId: CONTRACTS.vault });
    const res = await handleTipQuote(get("/api/tip-quote?asset=xlm&amount=10"), roomy(), { quoteXlm: () => Promise.reject(overflow) });
    expect(res.status).toBe(400);
    expect(await res.json()).toEqual({ error: "That amount is too large." });
  });

  it("answers 502 without the raw error when the network or anything else fails", async () => {
    const res = await handleTipQuote(get("/api/tip-quote?asset=xlm&amount=10"), roomy(), { quoteXlm: () => Promise.reject(new Error("fetch failed: ECONNRESET soroban-testnet")) });
    expect(res.status).toBe(502);
    expect(await res.json()).toEqual({ error: "We couldn't get the XLM price right now. Try again in a moment." });
  });

  it("limits each visitor, before any price is read", async () => {
    const limiter = new RateLimiter(1, 60_000);
    const quoteXlm = vi.fn(async () => 1_000_000n);
    expect((await handleTipQuote(get("/api/tip-quote?asset=xlm&amount=10"), limiter, { quoteXlm })).status).toBe(200);
    const blocked = await handleTipQuote(get("/api/tip-quote?asset=xlm&amount=10"), limiter, { quoteXlm });
    expect(blocked.status).toBe(429);
    expect(blocked.headers.get("retry-after")).toMatch(/^\d+$/);
    expect(quoteXlm).toHaveBeenCalledTimes(1);
    // another visitor still gets a quote
    expect((await handleTipQuote(get("/api/tip-quote?asset=xlm&amount=10", "2.2.2.2"), limiter, { quoteXlm })).status).toBe(200);
  });
});
