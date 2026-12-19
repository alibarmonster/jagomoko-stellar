/**
 * XLM amounts are a bigint of stroops (7 decimals), the unit the native asset contract uses. Like
 * lib/utils/money.ts for dollars, parsing and formatting never go through a float.
 */
export type Stroops = bigint;

export const STROOPS_PER_XLM = 10_000_000n;

/** Whole XLM digits accepted in an input: a trillion XLM is far beyond any tip. */
const MAX_WHOLE_DIGITS = 12;

const group = (n: bigint) => n.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ",");

/** Parses what a viewer typed ("12.5", "1,000", ".5") into stroops. Null for anything else, or zero. */
export function parseXlm(input: string): Stroops | null {
  const cleaned = input.trim().replace(/,/g, "");
  const m = /^(\d*)(?:\.(\d{0,7}))?$/.exec(cleaned);
  if (!m) return null;
  const whole = m[1] ?? "";
  const frac = m[2] ?? "";
  if (whole === "" && frac === "") return null;
  if (whole.length > MAX_WHOLE_DIGITS) return null;
  const stroops = BigInt(whole || "0") * STROOPS_PER_XLM + BigInt(frac.padEnd(7, "0"));
  return stroops > 0n ? stroops : null;
}

/** Stroops as XLM, every decimal kept and trailing zeros trimmed: 125000000 -> "12.5". */
export function formatXlm(stroops: Stroops): string {
  const negative = stroops < 0n;
  const abs = negative ? -stroops : stroops;
  const frac = (abs % STROOPS_PER_XLM).toString().padStart(7, "0").replace(/0+$/, "");
  return `${negative ? "−" : ""}${group(abs / STROOPS_PER_XLM)}${frac ? `.${frac}` : ""}`;
}
