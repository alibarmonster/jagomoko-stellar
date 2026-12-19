// Contract ids for handler test fixtures: the committed testnet deployment, the same ids
// test/setup.ts puts in indexer.chains[0].
import { loadDeployment } from "../../src/deployment.js";

const { contracts } = loadDeployment();

const id = (name: string): string => {
  const v = contracts[name];
  if (!v) throw new Error(`deployment.json has no ${name}`);
  return v;
};

export const QUEST_ESCROW = id("QuestEscrow");
export const CLIP_BOARD = id("ClipBoard");
/** mock USDC, the vault's main asset */
export const USDC = id("MockUSDC");
/** the native XLM Stellar Asset Contract */
export const XLM = id("XLM");
