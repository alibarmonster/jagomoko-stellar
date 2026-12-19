import { createPublicKey } from "node:crypto";
import { Address, hash, xdr } from "@stellar/stellar-sdk";
import type { Contracts } from "../chain/config";
import { ACCOUNT_WASM_HASH, SHARED_DEPLOYER, WEBAUTHN_VERIFIER_ADDRESS } from "../wallet/kit-config";

/**
 * What /api/relay agrees to pay the fee for. The relay sponsors exactly two things:
 *
 *  1. a call to a jagomoko contract, with a method one of the screens sends (lib/chain/calls.ts; a test
 *     checks this list against every builder there, so the two cannot drift apart);
 *  2. the deploy of a viewer's passkey wallet, exactly as smart-account-kit builds it: CreateContractV2
 *     from the kit's shared deployer, with the kit's account WASM and one passkey signer on our verifier
 *     (a P-256 key on the curve and a credential id of 1..=191 bytes), and no constructor policies.
 *
 * Everything else is refused with a reason. The authorization entries are read too: each must be an
 * address credential (a source-account credential would authorize as the relayer's own channel
 * account), its root must be an allowed jagomoko call, and every call inside it must stay on jagomoko
 * contracts, where a token may only be asked for `transfer` (a vault pulling the viewer's USDC is a
 * sub-invocation of the viewer's `deposit`). A direct token call, as the root of either the invocation
 * or an authorization, is never paid for.
 */

/** The contracts a viewer may call directly. Tokens and the mocks behind the pool are deliberately absent. */
type CallableContract = "registry" | "character" | "vault" | "jury" | "quests" | "battles" | "treasury" | "pool" | "clips" | "practiceFaucet";

export const ALLOWED_METHODS: Readonly<Record<CallableContract, readonly string[]>> = {
  registry: ["register", "queue_split", "apply_split", "set_moderator"],
  character: ["mint"],
  vault: ["deposit", "tip_xlm", "withdraw_creator", "rebalance"],
  jury: ["enlist", "leave", "vote", "resolve"],
  quests: ["back", "claim", "dispute", "create_quest", "propose_outcome", "finalize"],
  battles: ["join", "claim", "create_battle", "propose_outcome", "finalize"],
  treasury: ["vote", "propose", "propose_allocation", "execute"],
  pool: ["rebalance_mix", "set_mix"],
  clips: ["create_bounty", "fund_from_proposal", "return_proposal_funds", "submit_clip", "vote", "hide", "finalize"],
  practiceFaucet: ["claim"],
};

/** What a token may be asked for inside an authorized call: only the transfer a jagomoko contract makes. */
const TOKEN_METHODS_IN_TREE = new Set(["transfer"]);

/**
 * A passkey signer's key data is the 65-byte uncompressed P-256 key followed by the credential id
 * (smart-account-kit dist/utils.js buildKeyData). The account contract caps External key data at 256
 * bytes (MAX_EXTERNAL_KEY_SIZE: smart-account-kit dist/constants.js lines 42-43, enforced client-side by
 * validateExternalKeySize in dist/validation.js lines 35-39), so the credential id is 1..=191 bytes.
 */
const P256_KEY_BYTES = 65;
const MAX_KEY_DATA_BYTES = 256;

const MAX_AUTH_ENTRIES = 8;
const MAX_TREE_DEPTH = 8;
const MAX_TREE_NODES = 32;

export type RelayVerdict =
  /** `accounts`: the accounts that authorized it (for per-account limits); `deploy`: a wallet deploy */
  | { ok: true; deploy: boolean; accounts: string[] }
  /** 400: not readable XDR; 403: readable, but not something the relay pays for */
  | { ok: false; status: 400 | 403; reason: string };

class Refused extends Error {}
const refuse = (reason: string): never => {
  throw new Refused(reason);
};

function bytesEqual(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((v, i) => v === b[i]);
}

function addressOf(scAddress: xdr.ScAddress, what: string): string {
  try {
    return Address.fromScAddress(scAddress).toString();
  } catch {
    return refuse(`${what} is not an account or contract address`);
  }
}

/** The address an entry is signed by. Only address credentials: never the transaction source's. */
function signerOf(entry: xdr.SorobanAuthorizationEntry): string {
  const c = entry.credentials;
  switch (c.type) {
    case "sorobanCredentialsAddress":
      return addressOf(c.address.address, "the auth credential");
    case "sorobanCredentialsAddressV2":
      return addressOf(c.addressV2.address, "the auth credential");
    default:
      return refuse("source-account credentials are not accepted");
  }
}

interface Known {
  /** contract id -> key, for every deployed jagomoko contract (tokens included) */
  byId: Map<string, keyof Contracts>;
  tokens: Set<string>;
}

function known(c: Contracts): Known {
  const byId = new Map<string, keyof Contracts>();
  for (const [key, id] of Object.entries(c) as [keyof Contracts, string][]) if (id) byId.set(id, key);
  return { byId, tokens: new Set([c.usd, c.xlm].filter(Boolean)) };
}

/** A direct call: a jagomoko contract (never a token) and a method that contract allows. */
function checkDirectCall(invoke: xdr.InvokeContractArgs, k: Known, what: string) {
  const contract = addressOf(invoke.contractAddress, `the ${what}'s contract`);
  const key = k.byId.get(contract);
  const methods = key && key in ALLOWED_METHODS ? ALLOWED_METHODS[key as CallableContract] : undefined;
  if (!methods) return refuse(`the ${what} calls ${contract}, which is not a jagomoko contract the relay pays for`);
  const method = invoke.functionName.toString();
  if (!methods.includes(method)) return refuse(`the ${what} calls ${key}.${method}, which is not allowed`);
}

/** Every call inside an authorization stays on jagomoko contracts; a token only for a transfer. */
function checkTree(node: xdr.SorobanAuthorizedInvocation, k: Known, depth: number, count: { n: number }) {
  if (depth > MAX_TREE_DEPTH || ++count.n > MAX_TREE_NODES) refuse("the auth tree is too large");
  for (const sub of node.subInvocations) {
    const fn = sub.function;
    if (fn.type !== "sorobanAuthorizedFunctionTypeContractFn") refuse("an auth entry deploys a contract");
    else {
      const contract = addressOf(fn.contractFn.contractAddress, "a call in an auth entry");
      if (!k.byId.has(contract)) refuse(`an auth entry calls ${contract}, which is not a jagomoko contract`);
      const method = fn.contractFn.functionName.toString();
      if (k.tokens.has(contract) && !TOKEN_METHODS_IN_TREE.has(method)) refuse(`an auth entry asks a token for ${method}`);
    }
    checkTree(sub, k, depth + 1, count);
  }
}

function checkInvocation(invoke: xdr.InvokeContractArgs, auth: xdr.SorobanAuthorizationEntry[], c: Contracts): RelayVerdict {
  const k = known(c);
  checkDirectCall(invoke, k, "invocation");
  const accounts = new Set<string>();
  for (const entry of auth) {
    accounts.add(signerOf(entry));
    const root = entry.rootInvocation;
    if (root.function.type !== "sorobanAuthorizedFunctionTypeContractFn") refuse("an auth entry deploys a contract");
    else checkDirectCall(root.function.contractFn, k, "auth entry");
    checkTree(root, k, 1, { n: 0 });
  }
  return { ok: true, deploy: false, accounts: [...accounts] };
}

/** One passkey signer on our verifier, no constructor policies, salted with sha256(credential id). */
function checkDeployArgs(create: xdr.CreateContractArgsV2) {
  const preimage = create.contractIdPreimage;
  if (preimage.type !== "contractIdPreimageFromAddress") return refuse("the deploy is not from an address");
  if (addressOf(preimage.fromAddress.address, "the deployer") !== SHARED_DEPLOYER) refuse("the deploy is not from smart-account-kit's deployer");
  const executable = create.executable;
  if (executable.type !== "contractExecutableWasm" || xdr.encodeBytes(executable.wasmHash.toBytes(), "hex") !== ACCOUNT_WASM_HASH) {
    refuse("the deploy is not the smart-account-kit account WASM");
  }
  const [signers, policies, ...rest] = create.constructorArgs;
  if (rest.length || signers?.type !== "scvVec" || policies?.type !== "scvMap") return refuse("the wallet constructor arguments are not (signers, policies)");
  if ((policies.map ?? []).length !== 0) refuse("the wallet would install policies");
  const list = signers.vec ?? [];
  const signer = list[0]?.type === "scvVec" ? (list[0].vec ?? []) : [];
  const [tag, verifier, keyData] = signer;
  if (list.length !== 1 || signer.length !== 3 || tag?.type !== "scvSymbol" || tag.sym.toString() !== "External") {
    return refuse("the wallet must start with exactly one passkey signer");
  }
  if (verifier?.type !== "scvAddress" || addressOf(verifier.address, "the verifier") !== WEBAUTHN_VERIFIER_ADDRESS) refuse("the passkey signer is not on our WebAuthn verifier");
  const key = keyData?.type === "scvBytes" ? keyData.bytes.toBytes() : new Uint8Array();
  if (key.length <= P256_KEY_BYTES || key.length > MAX_KEY_DATA_BYTES) {
    refuse(`the passkey credential id must be 1 to ${MAX_KEY_DATA_BYTES - P256_KEY_BYTES} bytes`);
  }
  if (!isP256Point(key.subarray(0, P256_KEY_BYTES))) refuse("the passkey signer's key is not an uncompressed P-256 point");
  if (!bytesEqual(hash(key.subarray(P256_KEY_BYTES)), preimage.fromAddress.salt.toBytes())) refuse("the deploy salt does not match the passkey");
}

/** 0x04 ‖ x ‖ y, and (x, y) on the P-256 curve (node's key import refuses a point off the curve). */
function isP256Point(raw: Uint8Array): boolean {
  if (raw.length !== P256_KEY_BYTES || raw[0] !== 0x04) return false;
  const b64 = (bytes: Uint8Array) => Buffer.from(bytes).toString("base64url");
  try {
    createPublicKey({ key: { kty: "EC", crv: "P-256", x: b64(raw.subarray(1, 33)), y: b64(raw.subarray(33, 65)) }, format: "jwk" });
    return true;
  } catch {
    return false;
  }
}

function checkDeploy(create: xdr.CreateContractArgsV2, auth: xdr.SorobanAuthorizationEntry[]): RelayVerdict {
  checkDeployArgs(create);
  if (auth.length !== 1) refuse("a wallet deploy carries exactly one auth entry");
  const [entry] = auth as [xdr.SorobanAuthorizationEntry];
  if (signerOf(entry) !== SHARED_DEPLOYER) refuse("the deploy auth is not signed by smart-account-kit's deployer");
  const root = entry.rootInvocation;
  if (
    root.subInvocations.length !== 0 ||
    root.function.type !== "sorobanAuthorizedFunctionTypeCreateContractV2HostFn" ||
    !bytesEqual(root.function.createContractV2HostFn.toXdr(), create.toXdr())
  ) {
    refuse("the deploy auth does not match the deploy exactly");
  }
  return { ok: true, deploy: true, accounts: [] };
}

/**
 * Checks a relay request: `funcXdr` is the base64 HostFunction and `authXdr` the base64
 * SorobanAuthorizationEntry list, exactly what smart-account-kit POSTs to its relayerUrl.
 */
export function checkRelayRequest(funcXdr: string, authXdr: string[], c: Contracts): RelayVerdict {
  let func: xdr.HostFunction;
  let auth: xdr.SorobanAuthorizationEntry[];
  try {
    func = xdr.HostFunction.fromXdr(funcXdr, "base64");
    auth = authXdr.map((a) => xdr.SorobanAuthorizationEntry.fromXdr(a, "base64"));
  } catch {
    return { ok: false, status: 400, reason: "func/auth is not valid XDR" };
  }
  try {
    if (auth.length > MAX_AUTH_ENTRIES) refuse("too many auth entries");
    switch (func.type) {
      case "hostFunctionTypeInvokeContract":
        return checkInvocation(func.invokeContract, auth, c);
      case "hostFunctionTypeCreateContractV2":
        return checkDeploy(func.createContractV2, auth);
      default:
        return refuse("only jagomoko calls and passkey wallet deploys are relayed");
    }
  } catch (error) {
    if (error instanceof Refused) return { ok: false, status: 403, reason: error.message };
    // a value the XDR allows but our reading does not expect: still refused, never paid for
    return { ok: false, status: 403, reason: "the request could not be checked" };
  }
}
