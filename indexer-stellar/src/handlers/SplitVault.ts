import { indexer } from "envio";
import { cleanText, LIMITS } from "../lib/sanitize.js";
import { readTipMemo } from "../lib/tip-memo.js";
import { creditGuild, takeXP } from "../lib/guild.js";
import { assetOf, formatXlm, USDC_ASSET, XLM_ASSET, type Asset } from "../lib/assets.js";
import { bumpProtocol, eventId, FIELDS, recordActivity, smallInt, ZERO_ADDRESS, type Ctx, type EventMeta } from "../lib/domain.js";

// Every tip (USDC through deposit, XLM through tip_xlm, a completed quest's pool) is a Deposited
// event. `amount` and the cuts are in `asset` units and go to that asset's buckets; `usdValue`
// (6 decimals; equal to amount for USDC, priced by Reflector for XLM) feeds every cross-asset
// total. The XP the vault granted for it was already computed on chain from the USD value.
indexer.onEvent({ contract: "SplitVault", event: "Deposited", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  if (p.creatorCut + p.treasuryCut + p.communityCut !== p.amount) {
    throw new Error(`Deposit ${eventId(event)}: cuts do not sum to amount`);
  }
  const asset = assetOf(p.asset);
  const id = p.creatorId.toString();
  const c = await context.Creator.getOrThrow(id);
  const { anonymous, memo } = readTipMemo(p.memo);
  const usd: bigint = p.usdValue;

  context.Creator.set({
    ...c,
    ...(asset === "XLM"
      ? {
          creatorBalanceXlm: c.creatorBalanceXlm + p.creatorCut,
          treasuryBalanceXlm: c.treasuryBalanceXlm + p.treasuryCut,
          communityBalanceXlm: c.communityBalanceXlm + p.communityCut,
        }
      : {
          creatorBalance: c.creatorBalance + p.creatorCut,
          treasuryBalance: c.treasuryBalance + p.treasuryCut,
          communityBalance: c.communityBalance + p.communityCut,
        }),
    totalReceived: c.totalReceived + usd,
    tipCount: c.tipCount + 1,
  });
  context.Deposit.set({
    id: eventId(event),
    creator_id: id,
    from: p.from,
    asset: p.asset,
    amount: p.amount,
    usdValue: usd,
    creatorCut: p.creatorCut,
    treasuryCut: p.treasuryCut,
    communityCut: p.communityCut,
    memo,
    anonymous,
    via: undefined, // EVM cross-chain tips only
    lzGuid: undefined,
    timestamp: BigInt(event.block.timestamp),
    txHash: event.transaction.hash,
  });

  // Quest pools are deposited by the escrow contract (no Player) — only real
  // viewers get their lifetime tipping total bumped.
  const tipper = await context.Player.get(p.from);
  if (tipper) context.Player.set({ ...tipper, totalTipped: tipper.totalTipped + usd });
  // an anonymous tip never makes a member or moves a guild's numbers, or the guild page would give
  // the tipper away; its XP is dropped here so it cannot land on a later action either
  if (anonymous) await takeXP(context, event, p.from);
  else await creditGuild(context, event, id, p.from, { tipped: usd });

  // the treasury's part at the tip's own USD price (exact for USDC)
  const treasuryUsd = p.amount === 0n ? 0n : (p.treasuryCut * usd) / p.amount;
  await bumpProtocol(context, { totalVolume: usd, totalTreasury: treasuryUsd });
  recordActivity(context, event, {
    kind: "Tip",
    creatorId: id,
    // the feed and the overlay read `actor`: for an anonymous tip it must not be the tipper
    actor: anonymous ? ZERO_ADDRESS : p.from,
    // USD; the asset and native amount are on the Deposit (refId)
    amount: usd,
    refId: eventId(event),
    text: memo,
    anonymous,
  });
});

indexer.onEvent({ contract: "SplitVault", event: "TreasuryFunded", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const id = p.creatorId.toString();
  const c = await context.Creator.getOrThrow(id);
  const reason = cleanText(p.reason, LIMITS.reason).value;
  // fund_treasury always moves USDC
  context.Creator.set({ ...c, treasuryBalance: c.treasuryBalance + p.amount });
  flow(context, event, id, "TreasuryFunded", p.from, "USDC", p.amount, reason);
  await bumpProtocol(context, { totalTreasury: p.amount });
  recordActivity(context, event, { kind: "TreasuryFunded", creatorId: id, actor: p.from, amount: p.amount, refId: eventId(event), text: reason });
});

indexer.onEvent({ contract: "SplitVault", event: "CreatorWithdrawn", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const id = p.creatorId.toString();
  const c = await context.Creator.getOrThrow(id);
  const asset = assetOf(p.asset);
  context.Creator.set(
    asset === "XLM"
      ? { ...c, creatorBalanceXlm: debit(c.creatorBalanceXlm, p.amount, "creatorBalanceXlm") }
      : { ...c, creatorBalance: debit(c.creatorBalance, p.amount, "creatorBalance") },
  );
  flow(context, event, id, "CreatorWithdrawn", p.to, asset, p.amount, "");
});

indexer.onEvent({ contract: "SplitVault", event: "TreasurySpent", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const id = p.creatorId.toString();
  const c = await context.Creator.getOrThrow(id);
  const asset = assetOf(p.asset);
  context.Creator.set(
    asset === "XLM"
      ? { ...c, treasuryBalanceXlm: debit(c.treasuryBalanceXlm, p.amount, "treasuryBalanceXlm") }
      : { ...c, treasuryBalance: debit(c.treasuryBalance, p.amount, "treasuryBalance") },
  );
  flow(context, event, id, "TreasurySpent", p.to, asset, p.amount, "");
  // the feed's amount is USD; an XLM payout has no price on chain, so its amount goes in the text
  recordActivity(context, event, {
    kind: "TreasurySpent",
    creatorId: id,
    actor: p.to,
    amount: asset === "XLM" ? 0n : p.amount,
    refId: eventId(event),
    text: asset === "XLM" ? `Community treasury payout of ${formatXlm(p.amount)} XLM` : "Community treasury payout",
  });
});

indexer.onEvent({ contract: "SplitVault", event: "CommunitySpent", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const id = p.creatorId.toString();
  const c = await context.Creator.getOrThrow(id);
  // spend_community only pays USDC (juror fees)
  context.Creator.set({ ...c, communityBalance: debit(c.communityBalance, p.amount, "communityBalance") });
  flow(context, event, id, "CommunitySpent", p.to, "USDC", p.amount, "Juror fee");
});

indexer.onEvent({ contract: "SplitVault", event: "TreasuryTargetSet", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const c = await context.Creator.getOrThrow(p.creatorId.toString());
  context.Creator.set({ ...c, treasuryTargetBps: smallInt(p.bps) });
});

// Treasury yield (USDC only). The invested part earns on its own (no event), so the index keeps the
// shares and their cost; the live value comes from SplitVault.invested_value. Within one
// transaction a spend emits TreasuryDivested BEFORE TreasurySpent, so the liquid balance never
// dips below zero here.
indexer.onEvent({ contract: "SplitVault", event: "TreasuryInvested", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const id = p.creatorId.toString();
  const c = await context.Creator.getOrThrow(id);
  context.Creator.set({
    ...c,
    treasuryBalance: debit(c.treasuryBalance, p.assets, "treasuryBalance"),
    treasuryShares: c.treasuryShares + p.shares,
    treasuryInvestedCost: c.treasuryInvestedCost + p.assets,
  });
  flow(context, event, id, "TreasuryInvested", event.srcAddress, "USDC", p.assets, "Put to work");
  recordActivity(context, event, { kind: "TreasuryInvested", creatorId: id, actor: event.srcAddress, amount: p.assets, refId: eventId(event), text: "Treasury put to work" });
});

indexer.onEvent({ contract: "SplitVault", event: "TreasuryDivested", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const id = p.creatorId.toString();
  const c = await context.Creator.getOrThrow(id);
  if (p.shares > c.treasuryShares) throw new Error(`treasuryShares would go negative (${c.treasuryShares} - ${p.shares})`);
  // what the redeemed shares originally cost, so the rest keeps its cost basis
  const costOut = c.treasuryShares === 0n ? 0n : (c.treasuryInvestedCost * p.shares) / c.treasuryShares;
  context.Creator.set({
    ...c,
    treasuryBalance: c.treasuryBalance + p.assets,
    treasuryShares: c.treasuryShares - p.shares,
    treasuryInvestedCost: c.treasuryInvestedCost - costOut,
    treasuryYieldRealized: c.treasuryYieldRealized + (p.assets - costOut),
  });
  flow(context, event, id, "TreasuryDivested", event.srcAddress, "USDC", p.assets, "Pulled back out");
  recordActivity(context, event, { kind: "TreasuryDivested", creatorId: id, actor: event.srcAddress, amount: p.assets, refId: eventId(event), text: "Treasury pulled back out" });
});

/** The contract can never overdraw a bucket; if the index would, it is out of sync. */
function debit(balance: bigint, amount: bigint, what: string): bigint {
  if (amount > balance) throw new Error(`${what} would go negative (${balance} - ${amount})`);
  return balance - amount;
}

function flow(
  context: Ctx,
  event: EventMeta,
  creatorId: string,
  kind: "CreatorWithdrawn" | "TreasuryFunded" | "TreasurySpent" | "CommunitySpent" | "TreasuryInvested" | "TreasuryDivested",
  account: string,
  asset: Asset,
  amount: bigint,
  reason: string,
) {
  context.VaultFlow.set({
    id: eventId(event),
    creator_id: creatorId,
    kind,
    account,
    asset: asset === "XLM" ? XLM_ASSET : USDC_ASSET,
    amount,
    reason,
    timestamp: BigInt(event.block.timestamp),
    txHash: event.transaction.hash,
  });
}
