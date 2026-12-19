import { FriendlyError } from "../chain/errors";
import type { Usd } from "../utils/money";
import { STROOPS_PER_XLM, type Stroops } from "../utils/xlm";

/**
 * The XLM side of the tip panel: what an amount of XLM is worth before it is sent, and whether the
 * button may be pressed. The SplitVault prices XLM with Reflector and refuses a tip outside
 * $1-$100 (`MIN_USD` / `MAX_USD` in split_vault), so the panel checks the same bounds first.
 */

/** split_vault `MIN_USD` / `MAX_USD` (USD, 6 decimals). */
export const MIN_TIP_USD: Usd = 1_000_000n;
export const MAX_TIP_USD: Usd = 100_000_000n;

/** How long the amount has to stay unchanged before it is priced. */
export const QUOTE_DEBOUNCE_MS = 400;

export type XlmQuote =
  | { status: "idle" }
  | { status: "loading"; stroops: Stroops }
  | { status: "ok"; stroops: Stroops; usd: Usd }
  | { status: "error"; stroops: Stroops; error: string };

/**
 * Whether a tip of the quoted amount may be sent, and if not, the words for the button. With `stroops`,
 * a quote for any other amount (the field changed and the new price is not in yet) counts as loading.
 */
export function xlmTipCheck(q: XlmQuote, stroops?: Stroops | null): { ok: true; usd: Usd } | { ok: false; reason: string } {
  if (stroops !== undefined && q.status !== "idle" && q.stroops !== stroops) return { ok: false, reason: "Getting the XLM price…" };
  switch (q.status) {
    case "idle":
      return { ok: false, reason: "Enter an amount" };
    case "loading":
      return { ok: false, reason: "Getting the XLM price…" };
    case "error":
      return { ok: false, reason: q.error };
    case "ok":
      if (q.usd < MIN_TIP_USD) return { ok: false, reason: "At least $1 in XLM" };
      if (q.usd > MAX_TIP_USD) return { ok: false, reason: "At most $100 in XLM" };
      return { ok: true, usd: q.usd };
  }
}

type Timers = { setTimeout: (fn: () => void, ms: number) => unknown; clearTimeout: (id: unknown) => void };

/**
 * Prices the amount once typing pauses. Every new amount cancels the wait for the previous one, and
 * an answer that comes back after the amount changed is dropped, so the screen never shows the price
 * of an amount it no longer holds.
 */
export function createQuoter({
  fetchQuote,
  onChange,
  delayMs = QUOTE_DEBOUNCE_MS,
  timers = { setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms), clearTimeout: (id) => globalThis.clearTimeout(id as ReturnType<typeof setTimeout>) },
}: {
  fetchQuote: (stroops: Stroops) => Promise<Usd>;
  onChange: (q: XlmQuote) => void;
  delayMs?: number;
  timers?: Timers;
}) {
  let current: XlmQuote = { status: "idle" };
  let seq = 0;
  let timer: unknown = null;
  let disposed = false;

  const set = (q: XlmQuote) => {
    current = q;
    onChange(q);
  };

  return {
    request(stroops: Stroops | null) {
      if (disposed) return;
      if (stroops !== null && (current.status === "ok" || current.status === "loading") && current.stroops === stroops) return;
      const mine = ++seq;
      if (timer !== null) timers.clearTimeout(timer);
      timer = null;
      if (stroops === null) return set({ status: "idle" });
      set({ status: "loading", stroops });
      timer = timers.setTimeout(() => {
        timer = null;
        fetchQuote(stroops).then(
          (usd) => {
            if (!disposed && mine === seq) set({ status: "ok", stroops, usd });
          },
          (error: unknown) => {
            if (!disposed && mine === seq) set({ status: "error", stroops, error: error instanceof FriendlyError ? error.message : "We couldn't get the XLM price right now." });
          },
        );
      }, delayMs);
    },
    dispose() {
      disposed = true;
      if (timer !== null) timers.clearTimeout(timer);
      timer = null;
    },
  };
}

/** Asks our /api/tip-quote route (which reads the vault's `quote_xlm`) what `stroops` are worth. */
export async function fetchXlmQuote(stroops: Stroops, fetchImpl: (url: string, init?: RequestInit) => Promise<Response> = fetch): Promise<Usd> {
  let res: Response;
  try {
    res = await fetchImpl(`/api/tip-quote?asset=xlm&amount=${stroops.toString()}`, { cache: "no-store" });
  } catch {
    throw new FriendlyError("Can't reach the network. Check your connection and try again.");
  }
  const body = (await res.json().catch(() => null)) as { usd?: unknown; error?: unknown } | null;
  if (!res.ok) throw new FriendlyError(typeof body?.error === "string" ? body.error : "We couldn't get the XLM price right now.");
  if (typeof body?.usd !== "string" || !/^\d{1,30}$/.test(body.usd)) throw new FriendlyError("We couldn't get the XLM price right now.");
  return BigInt(body.usd);
}

/** The sample world's XLM price, $0.12 (USD 6 decimals per XLM), so the demo works offline. */
export const SAMPLE_XLM_PRICE: Usd = 120_000n;

/** What the sample world says `stroops` are worth, rounded down like the vault. */
export async function sampleXlmQuote(stroops: Stroops): Promise<Usd> {
  return (stroops * SAMPLE_XLM_PRICE) / STROOPS_PER_XLM;
}
