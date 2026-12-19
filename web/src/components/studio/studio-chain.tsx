"use client";

/**
 * Chain studio: every action is a real transaction against the realm this account owns, sent as one
 * invocation whose fee the relayer pays (see lib/wallet). The streamer never pays or sees a fee. After each action it waits for
 * the live record to reach that transaction, then tells every live screen to refresh.
 *
 * What a studio screen SHOWS (quests, battles, balances, the split) comes from the live record;
 * this provider only holds what is not on chain, the overlay look.
 */

import * as React from "react";
import { isStellarAddress } from "@/lib/chain/address";
import { createCalls, toId, type Call, type CallBuilders } from "@/lib/chain/calls";
import { CLIPS_LIVE, CONTRACTS } from "@/lib/chain/config";
import { friendlyError } from "@/lib/chain/errors";
import { needMoney } from "@/components/session-core";
import { waitForIndexer } from "@/lib/data/client";
import { load, save } from "@/lib/utils/persist";
import { cleanText, LIMITS } from "@/lib/utils/sanitize";
import { DATA_CHANGED_EVENT } from "@/components/app/auto-refresh";
import { useSession, type Result } from "@/components/session";
import { INITIAL, StudioContext, validProof, type StudioApi, type StudioState } from "./studio-core";

const OVERLAY_KEY = "jagomoko.chain-studio.overlay.v1";
const fail =(error: string): { ok: false; error: string } => ({ ok: false, error });
const CLIPS_OFF = "Clip bounties aren't switched on yet.";

export default function ChainStudioProvider({ children }: { children: React.ReactNode }) {
  const session = useSession();
  const [overlay, setOverlay] = React.useState<StudioState["overlay"]>(INITIAL.overlay);
  const [ready, setReady] = React.useState(false);

  React.useEffect(() => {
    const saved = load<Partial<StudioState["overlay"]>>(OVERLAY_KEY);
    if (saved) setOverlay({ ...INITIAL.overlay, ...saved });
    setReady(true);
  }, []);

  // the actions are created once and read the latest session through a ref
  const latest = React.useRef({ realm: session.state.realm, address: session.address, send: session.send, refresh: session.refresh, balance: session.state.balance });
  latest.current = { realm: session.state.realm, address: session.address, send: session.send, refresh: session.refresh, balance: session.state.balance };

  const actions = React.useMemo<StudioApi["actions"]>(() => {
    const realmId = (): bigint | null => {
      const r = latest.current.realm;
      return r ? toId(r.creatorId) : null;
    };

    /** Sends one call for this account, waits for the live record, and refreshes every live screen. */
    async function run(build: (calls: CallBuilders) => Call[]): Promise<Result> {
      const me = latest.current.address;
      if (!me) return fail("Sign in first.");
      let list: Call[];
      try {
        list = build(createCalls(CONTRACTS, me));
      } catch (error) {
        // a bad address in the form, an id out of range: say what went wrong instead of guessing
        return fail(friendlyError(error));
      }
      const sent = await latest.current.send(list);
      if (!sent.ok) return sent;
      await waitForIndexer(sent.value.blockNumber);
      await latest.current.refresh();
      window.dispatchEvent(new Event(DATA_CHANGED_EVENT));
      return { ok: true, value: undefined, tx: sent.value.hash };
    }

    const needRealm = "Start your guild first.";

    return {
      async createQuest({ title, minutes }) {
        const t = cleanText(title, LIMITS.title).value;
        if (t.length < 4) return fail("Give the quest a clear title (at least a few words).");
        const id = realmId();
        if (id === null) return fail(needRealm);
        const deadline = BigInt(Math.floor(Date.now() / 1000) + Math.round(minutes * 60));
        return run((calls) => calls.createQuest(id, t, deadline));
      },

      async createBattle({ question, sideA, sideB, minutes, pointsMode }) {
        const q = cleanText(question, LIMITS.title).value;
        const a = cleanText(sideA, LIMITS.side).value;
        const b = cleanText(sideB, LIMITS.side).value;
        if (q.length < 4) return fail("Ask a clear question (at least a few words).");
        if (!a || !b) return fail("Name both sides.");
        if (a.toLowerCase() === b.toLowerCase()) return fail("The two sides need different names.");
        const id = realmId();
        if (id === null) return fail(needRealm);
        const closeTime = BigInt(Math.floor(Date.now() / 1000) + Math.round(minutes * 60));
        return run((calls) => calls.createBattle(id, q, a, b, closeTime, pointsMode));
      },

      async reportQuest(rawId, verdict, proofUrl) {
        const proof = validProof(proofUrl, verdict === "Yes");
        if (!proof.ok) return fail(proof.error);
        const id = toId(rawId);
        if (id === null) return fail("We couldn't find that quest.");
        return run((calls) => calls.proposeQuestOutcome(id, verdict === "Yes", proof.url ?? ""));
      },

      async reportBattle(rawId, sideAWon, proofUrl) {
        const proof = validProof(proofUrl, false);
        if (!proof.ok) return fail(proof.error);
        const id = toId(rawId);
        if (id === null) return fail("We couldn't find that battle.");
        return run((calls) => calls.proposeBattleOutcome(id, sideAWon, proof.url ?? ""));
      },

      async finalize(kind, rawId) {
        const id = toId(rawId);
        if (id === null) return fail("We couldn't find that.");
        return run((calls) => (kind === "q" ? calls.finalizeQuest(id) : calls.finalizeBattle(id)));
      },

      skipWindow() {
        // the challenge window is enforced by the contract: there is nothing to skip
      },

      async queueSplit(split) {
        if (split.creatorBps + split.treasuryBps + split.communityBps !== 10_000) return fail("The split has to add up to 100%.");
        if (split.treasuryBps + split.communityBps < 200) return fail("At least 2% has to go to the community.");
        const id = realmId();
        if (id === null) return fail(needRealm);
        return run((calls) => calls.queueSplit(id, split));
      },

      async applySplit() {
        const id = realmId();
        if (id === null) return fail(needRealm);
        return run((calls) => calls.applySplit(id));
      },

      async addModerator(who) {
        const address = who.trim();
        if (!isStellarAddress(address)) return fail("Enter their account address. It starts with G or C.");
        const id = realmId();
        if (id === null) return fail(needRealm);
        return run((calls) => calls.setModerator(id, address, true));
      },

      async removeModerator(who) {
        if (!isStellarAddress(who)) return fail("We couldn't find that moderator.");
        const id = realmId();
        if (id === null) return fail(needRealm);
        return run((calls) => calls.setModerator(id, who, false));
      },

      async withdraw(asset = "usdc") {
        const id = realmId();
        const to = latest.current.address;
        if (id === null) return fail(needRealm);
        if (!to || !isStellarAddress(to)) return fail("Your account is still starting. Try again in a moment.");
        return run((calls) => (asset === "xlm" ? calls.withdrawCreator(id, CONTRACTS.xlm, to) : calls.withdrawEarnings(id, to)));
      },

      async createBounty({ title, reward, clipMinutes, voteMinutes }) {
        if (!CLIPS_LIVE) return fail(CLIPS_OFF);
        const t = cleanText(title, 80).value;
        if (t.length < 4) return fail("Give the bounty a clear title, like “Best clutch of the week”.");
        if (reward < 0n) return fail("The reward can't be negative.");
        if (clipMinutes < 1 || voteMinutes < 1) return fail("Give clips and votes at least a minute each.");
        if (clipMinutes + voteMinutes > 30 * 24 * 60) return fail("A bounty can run for 30 days at most.");
        const short = reward > 0n ? needMoney(latest.current.balance, reward) : null;
        if (short) return fail(short);
        const id = realmId();
        if (id === null) return fail(needRealm);
        // a little slack so the minimum window still holds when the transaction lands a few seconds later
        const start = Math.floor(Date.now() / 1000) + 15;
        const submitEnd = BigInt(start + Math.round(clipMinutes * 60));
        const voteEnd = submitEnd + BigInt(Math.round(voteMinutes * 60));
        return run((calls) => calls.createBounty(id, t, reward, submitEnd, voteEnd));
      },

      async askCommunity({ amount, description }) {
        if (!CLIPS_LIVE) return fail(CLIPS_OFF);
        if (amount <= 0n) return fail("Enter an amount greater than zero.");
        const d = cleanText(description, LIMITS.description, { multiline: true }).value;
        if (d.length < 10) return fail("Tell the community what the money is for (at least a sentence).");
        const id = realmId();
        if (id === null) return fail(needRealm);
        return run((calls) => calls.askCommunity(id, amount, d));
      },

      async fundBounty(rawBounty, rawProposal) {
        if (!CLIPS_LIVE) return fail(CLIPS_OFF);
        const bounty = toId(rawBounty);
        const proposal = toId(rawProposal);
        if (bounty === null || proposal === null) return fail("We couldn't find that.");
        return run((calls) => calls.fundBounty(bounty, proposal));
      },

      async returnPayout(rawProposal) {
        if (!CLIPS_LIVE) return fail(CLIPS_OFF);
        const proposal = toId(rawProposal);
        if (proposal === null) return fail("We couldn't find that payout.");
        return run((calls) => calls.returnPayout(proposal));
      },

      async hideClip(rawClip, hidden) {
        if (!CLIPS_LIVE) return fail(CLIPS_OFF);
        const clip = toId(rawClip);
        if (clip === null) return fail("We couldn't find that clip.");
        return run((calls) => calls.hideClip(clip, hidden));
      },

      async settleBounty(rawBounty) {
        if (!CLIPS_LIVE) return fail(CLIPS_OFF);
        const bounty = toId(rawBounty);
        if (bounty === null) return fail("We couldn't find that bounty.");
        return run((calls) => calls.finalizeBounty(bounty));
      },

      setOverlay(patch) {
        setOverlay((current) => {
          const next = { ...current, ...patch };
          save(OVERLAY_KEY, next);
          return next;
        });
      },

      reset() {},
    };
  }, []);

  const state = React.useMemo<StudioState>(() => ({ ...INITIAL, overlay }), [overlay]);
  const value = React.useMemo<StudioApi>(() => ({ ready, state, actions }), [ready, state, actions]);
  return <StudioContext.Provider value={value}>{children}</StudioContext.Provider>;
}
