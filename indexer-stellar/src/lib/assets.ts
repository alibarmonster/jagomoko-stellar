import { loadDeployment } from "../deployment.js";

/**
 * The two tokens the SplitVault splits: mock USDC (6 decimals, the vault's main asset) and native
 * XLM through its Stellar Asset Contract (stroops, 7 decimals). Each has its own buckets on chain,
 * and so on the Creator. The ids come from the committed deployment (deployment.json).
 */
export type Asset = "USDC" | "XLM";

const { contracts } = loadDeployment();

function contractId(name: string): string {
  const id = contracts[name];
  if (!id) throw new Error(`deployment.json has no ${name} contract id`);
  return id;
}

export const USDC_ASSET = contractId("MockUSDC");
export const XLM_ASSET = contractId("XLM");

/** Which buckets a vault event moves. Any other token is an index/contract mismatch. */
export function assetOf(asset: string): Asset {
  if (asset === USDC_ASSET) return "USDC";
  if (asset === XLM_ASSET) return "XLM";
  throw new Error(`Unknown asset ${asset}`);
}

const STROOPS_PER_XLM = 10_000_000n;

/** Stroops as an XLM amount for feed text: "12.5". */
export function formatXlm(stroops: bigint): string {
  const sign = stroops < 0n ? "-" : "";
  const abs = stroops < 0n ? -stroops : stroops;
  const frac = (abs % STROOPS_PER_XLM).toString().padStart(7, "0").replace(/0+$/, "");
  return `${sign}${abs / STROOPS_PER_XLM}${frac ? `.${frac}` : ""}`;
}
