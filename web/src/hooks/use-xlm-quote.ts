"use client";

import * as React from "react";
import { createQuoter, fetchXlmQuote, sampleXlmQuote, type XlmQuote } from "@/lib/tips/xlm-quote";

/**
 * The USD value of `stroops` of XLM, priced once typing pauses (lib/tips/xlm-quote.ts). Live, it asks
 * /api/tip-quote (the vault's Reflector price); the sample world uses its own fixed price, offline.
 * `null` means no amount, and gives "idle".
 */
export function useXlmQuote(stroops: bigint | null, sample: boolean): XlmQuote {
  const [quote, setQuote] = React.useState<XlmQuote>({ status: "idle" });
  const quoter = React.useRef<ReturnType<typeof createQuoter> | null>(null);

  React.useEffect(() => {
    const q = createQuoter({ fetchQuote: sample ? sampleXlmQuote : (s) => fetchXlmQuote(s), onChange: setQuote });
    quoter.current = q;
    return () => {
      q.dispose();
      quoter.current = null;
    };
  }, [sample]);

  React.useEffect(() => {
    quoter.current?.request(stroops);
  }, [stroops, sample]);

  return quote;
}
