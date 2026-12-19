import { Address, nativeToScVal, type xdr } from "@stellar/stellar-sdk";
import type { Contracts } from "../chain/config";
import { readContract } from "../chain/reads";
import { formatUsd, type Usd } from "../utils/money";

/**
 * The Community Pool (contract v2): where guild treasuries earn yield. A guild votes how much of its
 * treasury goes in (Allocate, up to 50%); jagomoko's curator splits the pool between token staking
 * (a share vault over mUSDC) and liquid staking (a mock leg that earns a staking rate on mUSDC).
 * Everything here is read live from the chain; the index only records money going in and out.
 */

export interface PoolSnapshot {
  /** the share of the pool the curator wants in liquid staking */
  lstBps: number;
  /** after an emergency exit: everything idle */
  parked: boolean;
  idle: bigint;
  /** what the token staking leg pays out now */
  stable: bigint;
  /** what the liquid staking leg pays out now (after its exit fee) */
  lst: bigint;
  stableAprBps: number;
  lstAprBps: number;
  /** the liquid staking leg's instant exit fee */
  instantFeeBps: number;
  /** the leg's unbonding wait (0: the Stellar mock leg only has the instant exit) */
  unbondingSeconds: number;
}

/** One guild's treasury, as the SplitVault counts it. */
export interface TreasuryPool {
  liquid: bigint;
  /** what the guild's pool shares pay out now */
  invested: bigint;
  /** the share of the treasury the guild voted to put in */
  targetBps: number;
}

const BPS = 10_000n;
/** SplitVault.MIN_REBALANCE_BPS: a smaller move is skipped on chain */
const MIN_MOVE_BPS = 100n;

export const poolTotal = (p: PoolSnapshot) => p.idle + p.stable + p.lst;

/** How the pool is split right now, as fractions of it (idle money counts with token staking). */
export function mixOf(p: PoolSnapshot): { stable: number; lst: number } {
  const total = poolTotal(p);
  if (total === 0n) return { stable: 1 - p.lstBps / 10_000, lst: p.lstBps / 10_000 };
  const lst = Number((p.lst * 10_000n) / total) / 10_000;
  return { stable: 1 - lst, lst };
}

/** The pool's yield right now, weighted by what sits in each leg (the target mix while empty). */
export function blendedAprBps(p: PoolSnapshot): number {
  const { stable, lst } = mixOf(p);
  return Math.round(stable * p.stableAprBps + lst * p.lstAprBps);
}

/** 800 -> "8%", 1050 -> "10.5%" */
export function formatApr(bps: number): string {
  const pct = bps / 100;
  return `${Number.isInteger(pct) ? pct : pct.toFixed(1)}%`;
}

/**
 * Roughly what setting the liquid staking share to `targetBps` moves once the pool rebalances: mUSDC
 * staked in the liquid staking leg (positive) or taken back out through its instant exit (negative).
 * Rough because the exit fee shifts it a little.
 */
export function mixMove(p: PoolSnapshot, targetBps: number): bigint {
  return (poolTotal(p) * BigInt(targetBps)) / BPS - p.lst;
}

/** The liquid staking leg's exit fee, "0.2%". */
export const exitFeeText = (p: Pick<PoolSnapshot, "instantFeeBps">) => `${(p.instantFeeBps / 100).toFixed(1)}%`;

/**
 * What the liquid staking leg is, for web3 mode. On Stellar it is `mock_lst_leg`: mUSDC principal that
 * earns a simulated staking rate and leaves through an instant door for a fee. There is no swap and no
 * second token, so there is no price to show.
 */
export function lstLegNote(p: Pick<PoolSnapshot, "instantFeeBps" | "unbondingSeconds">): string {
  const wait = p.unbondingSeconds > 0 ? ` instead of waiting ${Math.round(p.unbondingSeconds / 60)} minutes to unbond` : "";
  return `mUSDC staked in a mock liquid staking leg that earns a simulated rate. It leaves instantly for about ${exitFeeText(p)} in fees${wait}.`;
}

/** What a mix change does to the liquid staking leg, in web3 words (`move` from mixMove). */
export function mixNote(move: bigint): string {
  const about = formatUsd((move < 0n ? -move : move) as Usd);
  return move >= 0n ? `stakes about ${about} more in liquid staking` : `takes about ${about} out of liquid staking through its instant exit`;
}

/** Would SplitVault.rebalance move this treasury? (It skips drift under 1%, but always leaves on a 0 target.) */
export function needsRebalance(t: TreasuryPool): boolean {
  const total = t.liquid + t.invested;
  if (total === 0n) return false;
  if (t.targetBps === 0) return t.invested > 0n;
  const target = (total * BigInt(t.targetBps)) / BPS;
  const drift = target > t.invested ? target - t.invested : t.invested - target;
  return drift !== 0n && drift >= (total * MIN_MOVE_BPS) / BPS;
}

/** The share of the treasury that is in the pool right now, in basis points. */
export function investedBps(t: TreasuryPool): number {
  const total = t.liquid + t.invested;
  return total === 0n ? 0 : Number((t.invested * BPS) / total);
}

/** A contract read (lib/chain/reads), swappable in tests. */
export type ContractReader = <T>(contract: string, method: string, args: xdr.ScVal[]) => Promise<T>;

/** Reads the pool (and one guild's treasury) live, one simulated read per number, all at once. */
export async function readPool(
  c: Contracts,
  creatorId?: bigint,
  read: ContractReader = readContract,
): Promise<{ pool: PoolSnapshot; treasury: TreasuryPool | null }> {
  const [lstBps, parked, idle, stable, lst, stableApr, lstApr, instantFee, unbonding] = await Promise.all([
    read<number>(c.pool, "lst_bps", []),
    read<boolean>(c.pool, "parked", []),
    read<bigint>(c.pool, "idle_assets", []),
    read<bigint>(c.pool, "stable_value", []),
    read<bigint>(c.pool, "lst_value", []),
    read<number>(c.yieldVault, "apr_bps", []),
    read<number>(c.lstLeg, "apr_bps", []),
    read<number>(c.lstLeg, "instant_fee_bps", []),
    read<bigint>(c.lstLeg, "unbonding_period", []),
  ]);
  const pool: PoolSnapshot = {
    lstBps: Number(lstBps),
    parked,
    idle,
    stable,
    lst,
    stableAprBps: Number(stableApr),
    lstAprBps: Number(lstApr),
    instantFeeBps: Number(instantFee),
    unbondingSeconds: Number(unbonding),
  };
  if (creatorId === undefined) return { pool, treasury: null };

  const id = nativeToScVal(creatorId, { type: "u64" });
  const [buckets, invested, targetBps] = await Promise.all([
    read<{ treasury: bigint }>(c.vault, "buckets", [id, new Address(c.usd).toScVal()]),
    read<bigint>(c.vault, "invested_value", [id]),
    read<number>(c.vault, "treasury_target_bps", [id]),
  ]);
  return { pool, treasury: { liquid: buckets.treasury, invested, targetBps: Number(targetBps) } };
}

/**
 * What the sample world shows: a 70 / 30 pool, and NeonBlade's treasury ($24.86, lib/data/sample.ts)
 * with 40% in it: $9.94 went in, worth $10.02 now.
 */
export const SAMPLE_POOL: { pool: PoolSnapshot; treasury: TreasuryPool } = {
  pool: {
    lstBps: 3_000,
    parked: false,
    idle: 0n,
    stable: 420_000_000n,
    lst: 179_280_000n,
    stableAprBps: 800,
    lstAprBps: 1_000,
    instantFeeBps: 20,
    unbondingSeconds: 0,
  },
  treasury: { liquid: 14_920_000n, invested: 10_020_000n, targetBps: 4_000 },
};
