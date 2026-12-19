import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FriendlyError } from "../chain/errors";
import { createQuoter, fetchXlmQuote, MAX_TIP_USD, MIN_TIP_USD, QUOTE_DEBOUNCE_MS, xlmTipCheck, type XlmQuote } from "./xlm-quote";

const USD = 1_000_000n;

describe("xlmTipCheck: when the XLM tip button may be pressed", () => {
  it("uses the contract's $1 to $100 bounds", () => {
    expect(MIN_TIP_USD).toBe(1_000_000n);
    expect(MAX_TIP_USD).toBe(100_000_000n);
  });

  it("is enabled only for a fresh quote inside the bounds (both ends included)", () => {
    const ok = (usd: bigint): XlmQuote => ({ status: "ok", stroops: 1n, usd });
    expect(xlmTipCheck(ok(MIN_TIP_USD))).toEqual({ ok: true, usd: MIN_TIP_USD });
    expect(xlmTipCheck(ok(MAX_TIP_USD))).toEqual({ ok: true, usd: MAX_TIP_USD });
    expect(xlmTipCheck(ok(12n * USD))).toEqual({ ok: true, usd: 12n * USD });
  });

  it("is disabled below $1 and above $100, saying which", () => {
    expect(xlmTipCheck({ status: "ok", stroops: 1n, usd: MIN_TIP_USD - 1n })).toEqual({ ok: false, reason: "At least $1 in XLM" });
    expect(xlmTipCheck({ status: "ok", stroops: 1n, usd: MAX_TIP_USD + 1n })).toEqual({ ok: false, reason: "At most $100 in XLM" });
  });

  it("never passes a quote for another amount than the one in the field", () => {
    const q: XlmQuote = { status: "ok", stroops: 100n, usd: 5n * USD };
    expect(xlmTipCheck(q, 100n)).toEqual({ ok: true, usd: 5n * USD });
    expect(xlmTipCheck(q, 101n)).toEqual({ ok: false, reason: "Getting the XLM price…" });
    expect(xlmTipCheck({ status: "error", stroops: 100n, error: "x" }, 7n)).toEqual({ ok: false, reason: "Getting the XLM price…" });
  });

  it("is disabled with no amount, while the quote loads, and when it failed", () => {
    expect(xlmTipCheck({ status: "idle" })).toEqual({ ok: false, reason: "Enter an amount" });
    expect(xlmTipCheck({ status: "loading", stroops: 1n })).toEqual({ ok: false, reason: "Getting the XLM price…" });
    expect(xlmTipCheck({ status: "error", stroops: 1n, error: "The XLM price is out of date." })).toEqual({ ok: false, reason: "The XLM price is out of date." });
  });
});

describe("createQuoter: debounced quote requests", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("waits for typing to stop, then asks once for the last amount", async () => {
    const fetchQuote = vi.fn(async (s: bigint) => s / 10n);
    const seen: XlmQuote[] = [];
    const q = createQuoter({ fetchQuote, onChange: (s) => seen.push(s) });
    q.request(10n);
    q.request(100n);
    q.request(1_000n);
    expect(seen.at(-1)).toEqual({ status: "loading", stroops: 1_000n });
    await vi.advanceTimersByTimeAsync(QUOTE_DEBOUNCE_MS - 1);
    expect(fetchQuote).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(fetchQuote).toHaveBeenCalledTimes(1);
    expect(fetchQuote).toHaveBeenCalledWith(1_000n);
    expect(seen.at(-1)).toEqual({ status: "ok", stroops: 1_000n, usd: 100n });
  });

  it("drops an answer that arrives after the amount changed", async () => {
    let release!: (v: bigint) => void;
    const fetchQuote = vi.fn((s: bigint) => (s === 1n ? new Promise<bigint>((r) => (release = r)) : Promise.resolve(42n)));
    const seen: XlmQuote[] = [];
    const q = createQuoter({ fetchQuote, onChange: (s) => seen.push(s) });
    q.request(1n);
    await vi.advanceTimersByTimeAsync(QUOTE_DEBOUNCE_MS);
    q.request(2n);
    release(999n); // the slow, stale answer for 1n
    await vi.advanceTimersByTimeAsync(QUOTE_DEBOUNCE_MS);
    expect(seen.some((s) => s.status === "ok" && s.usd === 999n)).toBe(false);
    expect(seen.at(-1)).toEqual({ status: "ok", stroops: 2n, usd: 42n });
  });

  it("reports a failed quote with its sentence, and goes idle with no amount", async () => {
    const seen: XlmQuote[] = [];
    const q = createQuoter({ fetchQuote: () => Promise.reject(new FriendlyError("The XLM price is out of date.")), onChange: (s) => seen.push(s) });
    q.request(5n);
    await vi.advanceTimersByTimeAsync(QUOTE_DEBOUNCE_MS);
    expect(seen.at(-1)).toEqual({ status: "error", stroops: 5n, error: "The XLM price is out of date." });
    q.request(null);
    expect(seen.at(-1)).toEqual({ status: "idle" });
  });

  it("never asks again for the amount it already has a quote for", async () => {
    const fetchQuote = vi.fn(async () => 7n);
    const q = createQuoter({ fetchQuote, onChange: () => {} });
    q.request(5n);
    await vi.advanceTimersByTimeAsync(QUOTE_DEBOUNCE_MS);
    q.request(5n);
    await vi.advanceTimersByTimeAsync(QUOTE_DEBOUNCE_MS);
    expect(fetchQuote).toHaveBeenCalledTimes(1);
  });

  it("does nothing once disposed", async () => {
    const fetchQuote = vi.fn(async () => 7n);
    const onChange = vi.fn();
    const q = createQuoter({ fetchQuote, onChange });
    q.request(5n);
    q.dispose();
    await vi.advanceTimersByTimeAsync(QUOTE_DEBOUNCE_MS * 2);
    expect(fetchQuote).not.toHaveBeenCalled();
    expect(onChange).toHaveBeenCalledTimes(1); // only the "loading" from before
  });
});

describe("fetchXlmQuote", () => {
  it("asks /api/tip-quote for the stroops and reads the USD value", async () => {
    const fetchImpl = vi.fn(async (_url: string) => new Response(JSON.stringify({ asset: "xlm", amount: "125000000", usd: "1500000", display: "$1.50" })));
    expect(await fetchXlmQuote(125_000_000n, fetchImpl)).toBe(1_500_000n);
    expect(fetchImpl).toHaveBeenCalledWith("/api/tip-quote?asset=xlm&amount=125000000", expect.anything());
  });

  it("turns the route's error into a sentence for the screen", async () => {
    const fetchImpl = async () => new Response(JSON.stringify({ error: "The XLM price is out of date." }), { status: 503 });
    await expect(fetchXlmQuote(1n, fetchImpl)).rejects.toThrow(new FriendlyError("The XLM price is out of date."));
  });

  it("refuses an answer that is not a plain integer", async () => {
    const fetchImpl = async () => new Response(JSON.stringify({ usd: "1.5" }));
    await expect(fetchXlmQuote(1n, fetchImpl)).rejects.toBeInstanceOf(FriendlyError);
  });
});
