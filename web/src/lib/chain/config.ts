import { StrKey } from "@stellar/stellar-sdk";
import deployment from "./deployment.json";

/** Stellar testnet. Links go to StellarExpert. */
export const NETWORK_PASSPHRASE = "Test SDF Network ; September 2015";
/** The Soroban RPC every read, simulation and wallet uses (NEXT_PUBLIC_STELLAR_RPC_URL, else the public testnet RPC). */
export const RPC_URL = process.env.NEXT_PUBLIC_STELLAR_RPC_URL || "https://soroban-testnet.stellar.org";

/**
 * The all-zero account (a valid G… address). An anonymous tip names it instead of the tipper (the
 * indexer writes the same value), an allocation proposal has it as its recipient, and reads use it as
 * their (never submitted) source account.
 */
export const ZERO_ADDRESS = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF";

/** Contract ids (C…). An empty string means that contract is not deployed, and its feature is off. */
export interface Contracts {
  registry: string;
  character: string;
  vault: string;
  jury: string;
  quests: string;
  battles: string;
  treasury: string;
  /** clip bounties (see CLIPS_LIVE) */
  clips: string;
  /** mock USDC: the practice gold every screen counts (6 decimals) */
  usd: string;
  /** the native XLM Stellar Asset Contract */
  xlm: string;
  /** the $100 practice gold tap (see FAUCET_LIVE) */
  practiceFaucet: string;
  /** the Community Pool and its two legs (see POOL_LIVE) */
  yieldVault: string;
  lstLeg: string;
  pool: string;
  /** the Reflector price oracle the vault prices XLM tips with */
  reflector: string;
}

type RequiredField = "registry" | "character" | "vault" | "jury" | "quests" | "battles" | "treasury" | "usd" | "xlm";
type OptionalField = Exclude<keyof Contracts, RequiredField>;

/** deployment name (contracts-stellar/deployments/<network>.json) for each field */
const REQUIRED: Record<RequiredField, string> = {
  registry: "CreatorRegistry",
  character: "Character",
  vault: "SplitVault",
  jury: "Jury",
  quests: "QuestEscrow",
  battles: "PredictionBattle",
  treasury: "CommunityTreasury",
  usd: "MockUSDC",
  xlm: "XLM",
};

/** a deployment without these still loads, with their feature switched off */
const OPTIONAL: Record<OptionalField, string> = {
  clips: "ClipBoard",
  practiceFaucet: "PracticeFaucet",
  yieldVault: "MockYieldVault",
  lstLeg: "MockLstLeg",
  pool: "PoolVault",
  reflector: "Reflector",
};

/** Reads and validates a deployment's contract ids ({ CreatorRegistry: "C…", .. }). */
export function parseContracts(raw: Record<string, string | undefined>): Contracts {
  const out = {} as Contracts;
  for (const [field, key] of Object.entries(REQUIRED) as [RequiredField, string][]) {
    const value = raw[key];
    if (!value || !StrKey.isValidContract(value)) throw new Error(`deployment.json: ${key} is not a contract id`);
    out[field] = value;
  }
  for (const [field, key] of Object.entries(OPTIONAL) as [OptionalField, string][]) {
    const value = raw[key];
    if (value !== undefined && !StrKey.isValidContract(value)) throw new Error(`deployment.json: ${key} is not a contract id`);
    out[field] = value ?? "";
  }
  return out;
}

/** Which features a set of contracts switches on. */
export function liveFlags(c: Contracts) {
  const deployed = c.vault !== "";
  return {
    deployed,
    clipsLive: deployed && c.clips !== "",
    poolLive: deployed && c.pool !== "" && c.lstLeg !== "" && c.yieldVault !== "",
    faucetLive: deployed && c.practiceFaucet !== "",
  };
}

export const CONTRACTS: Contracts = parseContracts(deployment.contracts as Record<string, string | undefined>);

const FLAGS = liveFlags(CONTRACTS);

/** True once `bun run sync:deployment` has copied a deployment in. */
export const DEPLOYED = FLAGS.deployed;

/** Clip bounties work once ClipBoard is deployed and synced in. */
export const CLIPS_LIVE = FLAGS.clipsLive;

/** The Community Pool (treasury yield) works once the pool and its legs are deployed and synced in. */
export const POOL_LIVE = FLAGS.poolLive;

/** Practice gold comes $100 at a time from PracticeFaucet. */
export const FAUCET_LIVE = FLAGS.faucetLive;

/** Tips from other chains were an EVM feature; the Stellar version has none. */
export const CROSSCHAIN_LIVE = false;

export const EXPLORER = { name: "StellarExpert", url: "https://stellar.expert/explorer/testnet" };

export const explorerTx = (hash: string) => `${EXPLORER.url}/tx/${hash}`;

/** A contract (C…) or account (G…) page. */
export const explorerAddress = (address: string) => `${EXPLORER.url}/${address.startsWith("C") ? "contract" : "account"}/${address}`;
