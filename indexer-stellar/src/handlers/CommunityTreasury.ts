import { indexer } from "envio";
import { cleanText, LIMITS } from "../lib/sanitize.js";
import { FIELDS, pairId, recordActivity, toProposalKind, toProposalStatus, ZERO_ADDRESS } from "../lib/domain.js";
import { creditGuild } from "../lib/guild.js";
import { USDC_ASSET } from "../lib/assets.js";

/** The feed's amount is USD: a spend of USDC carries one; an allocation (bps) or a spend of XLM does not. */
const feedAmount = (kind: "Spend" | "Allocate", asset: string | undefined, amount: bigint) => (kind === "Spend" && asset === USDC_ASSET ? amount : 0n);

indexer.onEvent({ contract: "CommunityTreasury", event: "ProposalCreated", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const creatorId = p.creatorId.toString();
  await context.Creator.getOrThrow(creatorId);
  const description = cleanText(p.description, LIMITS.description, { multiline: true }).value;
  const kind = toProposalKind(p.kind);

  context.Proposal.set({
    id: p.proposalId.toString(),
    creator_id: creatorId,
    proposer: p.proposer,
    kind,
    // an allocation has no recipient (None on chain)
    recipient: p.recipient ?? ZERO_ADDRESS,
    asset: p.asset,
    amount: p.amount,
    description,
    endsAt: p.endsAt,
    forWeight: 0n,
    againstWeight: 0n,
    voters: 0,
    status: "Active",
    createdAt: BigInt(event.block.timestamp),
    attachedTo_id: undefined,
    returned: false,
  });
  recordActivity(context, event, {
    kind: "ProposalCreated",
    creatorId,
    actor: p.proposer,
    // an allocation carries basis points, not money, so it has no dollar amount in the feed
    amount: feedAmount(kind, p.asset, p.amount),
    refId: p.proposalId.toString(),
    text: cleanText(description, LIMITS.memo).value,
  });
  await creditGuild(context, event, creatorId, p.proposer);
});

indexer.onEvent({ contract: "CommunityTreasury", event: "ProposalVoted", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const proposal = await context.Proposal.getOrThrow(p.proposalId.toString());
  context.Proposal.set({
    ...proposal,
    forWeight: proposal.forWeight + (p.support ? p.weight : 0n),
    againstWeight: proposal.againstWeight + (p.support ? 0n : p.weight),
    voters: proposal.voters + 1,
  });
  context.ProposalVote.set({
    id: pairId(p.proposalId, p.voter),
    proposal_id: proposal.id,
    voter: p.voter,
    support: p.support,
    weight: p.weight,
    timestamp: BigInt(event.block.timestamp),
  });
  recordActivity(context, event, {
    kind: "ProposalVoted",
    creatorId: proposal.creator_id,
    actor: p.voter,
    amount: p.weight,
    refId: proposal.id,
    text: p.support ? "voted for" : "voted against",
  });
  await creditGuild(context, event, proposal.creator_id, p.voter);
});

indexer.onEvent({ contract: "CommunityTreasury", event: "ProposalFinalized", fields: FIELDS }, async ({ event, context }) => {
  const p = event.params;
  const proposal = await context.Proposal.getOrThrow(p.proposalId.toString());
  const status = toProposalStatus(p.status);
  context.Proposal.set({ ...proposal, status });
  recordActivity(context, event, {
    kind: "ProposalFinalized",
    creatorId: proposal.creator_id,
    actor: event.srcAddress,
    amount: feedAmount(proposal.kind, proposal.asset, proposal.amount),
    refId: proposal.id,
    text: `Proposal ${status.toLowerCase()}`,
  });
});
