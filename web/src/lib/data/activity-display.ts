import { formatUsd } from "../utils/money";
import { formatXlm } from "../utils/xlm";
import type { Activity, ActivityKind, Proposal } from "./types";

/**
 * How amounts read in the live feed and on stream. A feed row's amount is USD; a tip sent in XLM also
 * carries its XLM amount, and reads in XLM first with its dollar value after it.
 */

/** "12.5 XLM (≈ $1.50)" for a tip in XLM, "$10" for one in USDC. */
export function tipAmountText(a: Pick<Activity, "amount" | "xlm">): string {
  return a.xlm !== undefined ? `${formatXlm(a.xlm)} XLM (≈ ${formatUsd(a.amount, { cents: "always" })})` : formatUsd(a.amount);
}

/** Amounts that are not dollars: a vote's weight (or, on a proposal, money already shown in its text). */
const NO_AMOUNT: ReadonlySet<ActivityKind> = new Set<ActivityKind>(["ProposalCreated", "ProposalVoted", "ClipVoted"]);

/**
 * The dollar badge at the end of a feed row, or null for none. A tip says its amount in the sentence.
 * A row with no USD value has none: an XLM treasury payout is recorded with amount 0 and its XLM
 * amount in the text ("Community treasury payout of 12.5 XLM"), so it never reads as "$0.00".
 */
export function activityBadge(a: Pick<Activity, "kind" | "amount">): string | null {
  if (a.kind === "Tip" || NO_AMOUNT.has(a.kind) || a.amount <= 0n) return null;
  return formatUsd(a.amount);
}

/** A spend's amount: "50 XLM" for one paid in XLM, "$20" for one in mock USDC. */
export function proposalAmountText(p: Pick<Proposal, "amount" | "xlm">): string {
  return p.xlm !== undefined ? `${formatXlm(p.xlm)} XLM` : formatUsd(p.amount);
}
