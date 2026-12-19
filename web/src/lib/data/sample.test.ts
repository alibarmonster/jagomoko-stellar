import { describe, expect, it } from "vitest";
import { levelForXp } from "../domain/xp";
import { StrKey } from "@stellar/stellar-sdk";
import { buildSampleWorld, sampleAddress } from "./sample";
import { tipAmountText } from "./activity-display";

describe("sample world", () => {
  const w = buildSampleWorld(1_760_000_000_000);

  it("is deterministic for a given clock", () => {
    expect(buildSampleWorld(1_760_000_000_000).players.map((p) => p.id)).toEqual(w.players.map((p) => p.id));
  });

  it("addresses look like addresses and are stable", () => {
    expect(StrKey.isValidEd25519PublicKey(sampleAddress("alice"))).toBe(true);
    expect(sampleAddress("alice")).toBe(sampleAddress("alice"));
    expect(sampleAddress("alice")).not.toBe(sampleAddress("bob"));
  });

  it("player levels follow the contract formula", () => {
    for (const p of w.players) expect(p.level).toBe(levelForXp(p.xp));
  });

  it("every quest and battle belongs to the realm and has a sane lifecycle", () => {
    for (const q of w.quests) {
      expect(q.creatorId).toBe(w.creator.id);
      if (q.status === "Failed") expect(q.refundable + q.toTreasury).toBe(q.pool);
      if (q.status === "Succeeded") expect(q.toCreatorVault).toBe(q.pool);
      if (q.status === "Proposed") expect(q.challengeDeadline).toBeGreaterThan(w.now);
    }
    for (const b of w.battles) {
      expect(b.creatorId).toBe(w.creator.id);
      if (b.pointsMode) expect(b.poolA + b.poolB).toBe(0n);
    }
  });

  it("the creator split is always valid", () => {
    const c = w.creator;
    expect(c.creatorBps + c.treasuryBps + c.communityBps).toBe(10_000);
    expect(c.treasuryBps + c.communityBps).toBeGreaterThanOrEqual(200);
  });

  it("proof links in the sample are all plain https", () => {
    for (const q of w.quests) if (q.proofUrl) expect(q.proofUrl.startsWith("https://")).toBe(true);
  });

  it("has an XLM tip and an XLM balance, so the demo shows both", () => {
    const xlmTips = w.activity.filter((a) => a.kind === "Tip" && a.xlm !== undefined);
    expect(xlmTips.length).toBeGreaterThan(0);
    for (const t of xlmTips) expect(tipAmountText(t)).toMatch(/^[\d,]+(\.\d+)? XLM \(≈ \$\d+\.\d\d\)$/);
    expect(w.creator.creatorBalanceXlm).toBeGreaterThan(0n);
  });

  it("every account in it is a Stellar account", () => {
    const accounts = [w.creator.owner, ...w.players.map((p) => p.id), ...w.activity.map((a) => a.actor)];
    for (const a of accounts) expect(StrKey.isValidEd25519PublicKey(a), a).toBe(true);
  });
});
