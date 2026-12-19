import { describe, expect, it } from "vitest";
import { scValToNative, StrKey, type xdr } from "@stellar/stellar-sdk";
import type { Contracts } from "../chain/config";
import { blendedAprBps, formatApr, formatPrice8, investedBps, mixMove, mixOf, needsRebalance, poolTotal, readPool, type ContractReader, type PoolSnapshot } from "./pool";

const USD = 1_000_000n;
const base: PoolSnapshot = {
  lstBps: 3_000,
  parked: false,
  idle: 0n,
  stable: 70n * USD,
  lst: 30n * USD,
  stableAprBps: 800,
  lstAprBps: 1_000,
  monPrice: 5_000_000n,
  swapFeeBps: 10,
  instantFeeBps: 20,
  unbondingSeconds: 600,
};

describe("the pool's numbers", () => {
  it("splits by what each leg holds, and by the target while empty", () => {
    expect(poolTotal(base)).toBe(100n * USD);
    expect(mixOf(base)).toEqual({ stable: 0.7, lst: 0.3 });
    expect(mixOf({ ...base, stable: 0n, lst: 0n })).toEqual({ stable: 0.7, lst: 0.3 });
  });

  it("weights the yield by the legs", () => {
    expect(blendedAprBps(base)).toBe(860);
    expect(formatApr(860)).toBe("8.6%");
    expect(formatApr(800)).toBe("8%");
    expect(formatPrice8(5_000_000n)).toBe("$0.050");
    expect(formatPrice8(250_000_000n)).toBe("$2.50");
  });

  it("estimates what a new liquid staking share moves", () => {
    expect(mixMove(base, 4_000)).toBe(10n * USD); // swap and stake $10 more
    expect(mixMove(base, 2_000)).toBe(-10n * USD); // unstake $10 and swap it back
    expect(mixMove(base, 3_000)).toBe(0n);
    expect(mixMove({ ...base, idle: 0n, stable: 0n, lst: 0n }, 5_000)).toBe(0n);
  });

  it("knows when a treasury is off its target by enough to rebalance", () => {
    expect(needsRebalance({ liquid: 60n * USD, invested: 40n * USD, targetBps: 4_000 })).toBe(false);
    expect(needsRebalance({ liquid: 100n * USD, invested: 0n, targetBps: 4_000 })).toBe(true);
    expect(needsRebalance({ liquid: 59_500_000n, invested: 40_500_000n, targetBps: 4_000 })).toBe(false); // 0.5% drift
    expect(needsRebalance({ liquid: 90n * USD, invested: 10n * USD, targetBps: 0 })).toBe(true);
    expect(needsRebalance({ liquid: 0n, invested: 0n, targetBps: 4_000 })).toBe(false);
    expect(investedBps({ liquid: 60n * USD, invested: 40n * USD, targetBps: 4_000 })).toBe(4_000);
  });
});

describe("readPool", () => {
  const cid = (n: number) => StrKey.encodeContract(Buffer.alloc(32, n));
  const C = { pool: cid(14), lstLeg: cid(13), yieldVault: cid(12), vault: cid(3), usd: cid(9) } as Contracts;
  const name: Record<string, string> = { [C.pool]: "pool", [C.lstLeg]: "lstLeg", [C.yieldVault]: "yieldVault", [C.vault]: "vault" };
  const answers: Record<string, unknown> = {
    "pool.lst_bps": 3_000,
    "pool.parked": false,
    "pool.idle_assets": 0n,
    "pool.stable_value": 70n * USD,
    "pool.lst_value": 30n * USD,
    "yieldVault.apr_bps": 800,
    "lstLeg.apr_bps": 1_000,
    "lstLeg.instant_fee_bps": 20,
    "lstLeg.unbonding_period": 600n,
    "vault.buckets": { creator: 1n, treasury: 60n * USD, community: 2n },
    "vault.invested_value": 40n * USD,
    "vault.treasury_target_bps": 4_000,
  };

  it("reads the pool, its legs and the guild's USDC treasury", async () => {
    const seen: { key: string; args: unknown[] }[] = [];
    const read = (async (contract: string, method: string, args: xdr.ScVal[]) => {
      const key = `${name[contract]}.${method}`;
      seen.push({ key, args: args.map((a) => scValToNative(a) as unknown) });
      if (!(key in answers)) throw new Error(`unexpected ${key}`);
      return answers[key];
    }) as ContractReader;

    const r = await readPool(C, 1n, read);
    // no swap on the Soroban leg: no price, no swap fee
    expect(r.pool).toEqual({ ...base, monPrice: 0n, swapFeeBps: 0 });
    expect(r.treasury).toEqual({ liquid: 60n * USD, invested: 40n * USD, targetBps: 4_000 });
    expect(seen.find((s) => s.key === "vault.buckets")!.args).toEqual([1n, C.usd]);
    expect(seen.filter((s) => s.key.startsWith("vault.")).every((s) => s.args[0] === 1n)).toBe(true);

    seen.length = 0;
    expect((await readPool(C, undefined, read)).treasury).toBeNull();
    expect(seen.some((s) => s.key.startsWith("vault."))).toBe(false);
  });
});
