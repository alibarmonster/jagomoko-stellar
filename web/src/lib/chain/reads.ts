import { Account, Address, BASE_FEE, Contract, nativeToScVal, rpc, scValToNative, TimeoutInfinite, TransactionBuilder, type xdr } from "@stellar/stellar-sdk";
import { cleanText, LIMITS } from "../utils/sanitize";
import { ROLES, type Role } from "../domain/roles";
import { CONTRACTS, NETWORK_PASSPHRASE, RPC_URL, ZERO_ADDRESS } from "./config";

export interface ViewerChainState {
  /** practice gold, in micro-dollars */
  balance: bigint;
  character: { role: Role; name: string; xp: bigint } | null;
  enlisted: boolean;
  /** the realm this account owns (a streamer), if any */
  realm: { creatorId: bigint; handle: string } | null;
}

let server: rpc.Server | undefined;
const rpcServer = () => (server ??= new rpc.Server(RPC_URL));

/**
 * Reads a contract by simulating one invocation: nothing is signed or submitted, so the source is a
 * dummy account (the zero account, never looked up). Works in the browser and on the server. A failed
 * simulation throws its error text, tagged with `contractId` so friendlyError can name the error.
 */
export async function readContract<T>(contract: string, method: string, args: xdr.ScVal[]): Promise<T> {
  return scValToNative(await readContractValue(contract, method, args)) as T;
}

/** `readContract`, returning the raw ScVal (for values scValToNative would flatten, such as enums). */
export async function readContractValue(contract: string, method: string, args: xdr.ScVal[]): Promise<xdr.ScVal> {
  const tx = new TransactionBuilder(new Account(ZERO_ADDRESS, "0"), { fee: BASE_FEE, networkPassphrase: NETWORK_PASSPHRASE })
    .addOperation(new Contract(contract).call(method, ...args))
    .setTimeout(TimeoutInfinite)
    .build();
  const sim = await rpcServer().simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) throw Object.assign(new Error(sim.error), { contractId: contract });
  if (!sim.result) throw Object.assign(new Error(`${method}: the simulation returned no result`), { contractId: contract });
  return sim.result.retval;
}

const address = (a: string) => new Address(a).toScVal();

/** Everything the header, the character sheet and the jury page need about one account. */
export async function readViewer(account: string): Promise<ViewerChainState> {
  const who = address(account);
  const [balance, hasCharacter, enlisted, realmId] = await Promise.all([
    readContract<bigint>(CONTRACTS.usd, "balance", [who]),
    readContract<boolean>(CONTRACTS.character, "has_character", [who]),
    readContract<boolean>(CONTRACTS.jury, "is_enlisted", [who]),
    readContract<bigint>(CONTRACTS.registry, "id_of_owner", [who]),
  ]);
  const realm =
    realmId === 0n
      ? null
      : { creatorId: realmId, handle: await readContract<string>(CONTRACTS.registry, "handle_of", [nativeToScVal(realmId, { type: "u64" })]) };
  if (!hasCharacter) return { balance, character: null, enlisted, realm };

  const profile = await readContract<{ role: number; name: string; xp: bigint }>(CONTRACTS.character, "profile_of", [who]);
  return {
    balance,
    enlisted,
    realm,
    // names are written by anyone, so they are cleaned the same way as everything else we show
    character: { role: ROLES[profile.role] ?? "Knight", name: cleanText(profile.name, LIMITS.name).value, xp: profile.xp },
  };
}

/** Is this exact handle already a realm? (Handles are lowercase, so this is also the case-insensitive check.) */
export async function isHandleTaken(handle: string): Promise<boolean> {
  const id = await readContract<bigint>(CONTRACTS.registry, "id_of_handle", [nativeToScVal(handle, { type: "string" })]);
  return id !== 0n;
}

/** What `stroops` of XLM are worth in USD (6 decimals) at the vault's Reflector price. */
export async function quoteXlm(stroops: bigint): Promise<bigint> {
  return readContract<bigint>(CONTRACTS.vault, "quote_xlm", [nativeToScVal(stroops, { type: "i128" })]);
}
