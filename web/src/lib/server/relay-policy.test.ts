import { generateKeyPairSync } from "node:crypto";
import { describe, expect, it } from "vitest";
import { Address, hash, Keypair, nativeToScVal, Operation, StrKey, xdr } from "@stellar/stellar-sdk";
import { createCalls, type Call, type CallBuilders } from "../chain/calls";
import { CONTRACTS, type Contracts } from "../chain/config";
import { ACCOUNT_WASM_HASH, deriveWalletAddress, SHARED_DEPLOYER, WEBAUTHN_VERIFIER_ADDRESS } from "../wallet/kit-config";
import { ALLOWED_METHODS, checkRelayRequest } from "./relay-policy";

// ---- real XDR, built the way smart-account-kit builds it ----------------------------------------------

const CREDENTIAL_ID = new TextEncoder().encode("relay-policy-test-credential");
const WALLET = deriveWalletAddress(CREDENTIAL_ID);
const STRANGER = StrKey.encodeContract(new Uint8Array(32).fill(9));
const ATTACKER = Keypair.fromRawEd25519Seed(new Uint8Array(32).fill(5)).publicKey();

const addr = (a: string) => new Address(a).toScVal();
const i128 = (n: bigint) => nativeToScVal(n, { type: "i128" });

/** The host function a call becomes, through the SDK's own operation builder. */
function hostFunction(contract: string, method: string, args: xdr.ScVal[]): xdr.HostFunction {
  const op = Operation.invokeContractFunction({ contract, function: method, args });
  const body = op.body;
  if (body.type !== "invokeHostFunction") throw new Error(`unexpected operation ${body.type}`);
  return body.invokeHostFunctionOp.hostFunction;
}

const fromCall = (call: Call) => hostFunction(call.contract, call.method, call.args);

function invocation(contract: string, method: string, args: xdr.ScVal[], subs: xdr.SorobanAuthorizedInvocation[] = []) {
  return new xdr.SorobanAuthorizedInvocation({
    function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeContractFn(
      new xdr.InvokeContractArgs({ contractAddress: Address.fromString(contract).toScAddress(), functionName: method, args }),
    ),
    subInvocations: subs,
  });
}

function rootOf(func: xdr.HostFunction, subs: xdr.SorobanAuthorizedInvocation[] = []) {
  if (func.type !== "hostFunctionTypeInvokeContract") throw new Error("not an invocation");
  return new xdr.SorobanAuthorizedInvocation({
    function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeContractFn(func.invokeContract),
    subInvocations: subs,
  });
}

function addressCredentials(address: string) {
  return new xdr.SorobanAddressCredentials({
    address: Address.fromString(address).toScAddress(),
    nonce: xdr.Int64.fromString("7"),
    signatureExpirationLedger: 1_000,
    signature: xdr.ScVal.scvVoid(),
  });
}

function entry(root: xdr.SorobanAuthorizedInvocation, credentials: "address" | "v2" | "source" = "address", address = WALLET) {
  const creds =
    credentials === "source"
      ? xdr.SorobanCredentials.sorobanCredentialsSourceAccount()
      : credentials === "v2"
        ? xdr.SorobanCredentials.sorobanCredentialsAddressV2(addressCredentials(address))
        : xdr.SorobanCredentials.sorobanCredentialsAddress(addressCredentials(address));
  return new xdr.SorobanAuthorizationEntry({ credentials: creds, rootInvocation: root }).toXdr("base64");
}

const check = (func: xdr.HostFunction, auth: string[], c: Contracts = CONTRACTS) => checkRelayRequest(func.toXdr("base64"), auth, c);

const calls = createCalls(CONTRACTS, WALLET);
const usdTransfer = (amount: bigint, to = CONTRACTS.vault) => invocation(CONTRACTS.usd, "transfer", [addr(WALLET), addr(to), i128(amount)]);

// ---- the wallet deploy, as smart-account-kit dist/kit/deploy-ops.js builds it ---------------------------

function hex(value: string) {
  return Uint8Array.from(value.match(/../g) ?? [], (b) => Number.parseInt(b, 16));
}

/** A real uncompressed P-256 point, as a passkey's attestation gives it. */
function p256PublicKey(): Uint8Array {
  const jwk = generateKeyPairSync("ec", { namedCurve: "P-256" }).publicKey.export({ format: "jwk" }) as { x: string; y: string };
  return new Uint8Array([4, ...Buffer.from(jwk.x, "base64url"), ...Buffer.from(jwk.y, "base64url")]);
}
const PUBLIC_KEY = p256PublicKey();

type DeployOpts = {
  wasm?: string;
  deployer?: string;
  verifier?: string;
  salt?: Uint8Array;
  signers?: number;
  policies?: boolean;
  subs?: boolean;
  authDeployer?: string;
  publicKey?: Uint8Array;
  credentialId?: Uint8Array;
};

function deploy(opts: DeployOpts = {}) {
  const credentialId = opts.credentialId ?? CREDENTIAL_ID;
  const keyData = new Uint8Array([...(opts.publicKey ?? PUBLIC_KEY), ...credentialId]);
  const signer = xdr.ScVal.scvVec([xdr.ScVal.scvSymbol("External"), addr(opts.verifier ?? WEBAUTHN_VERIFIER_ADDRESS), xdr.ScVal.scvBytes(keyData)]);
  const policies = opts.policies ? [new xdr.ScMapEntry({ key: addr(STRANGER), val: xdr.ScVal.scvVoid() })] : [];
  const op = Operation.createCustomContract({
    address: Address.fromString(opts.deployer ?? SHARED_DEPLOYER),
    wasmHash: hex(opts.wasm ?? ACCOUNT_WASM_HASH),
    salt: opts.salt ?? hash(credentialId),
    constructorArgs: [xdr.ScVal.scvVec(Array.from({ length: opts.signers ?? 1 }, () => signer)), xdr.ScVal.scvMap(policies)],
  });
  const body = op.body;
  if (body.type !== "invokeHostFunction") throw new Error("unexpected operation");
  const func = body.invokeHostFunctionOp.hostFunction;
  if (func.type !== "hostFunctionTypeCreateContractV2") throw new Error("unexpected host function");
  const root = new xdr.SorobanAuthorizedInvocation({
    function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeCreateContractV2HostFn(func.createContractV2),
    subInvocations: opts.subs ? [usdTransfer(1n)] : [],
  });
  return { func, auth: [entry(root, "address", opts.authDeployer ?? SHARED_DEPLOYER)] };
}

// ---- tests ---------------------------------------------------------------------------------------------

describe("relay policy: jagomoko invocations", () => {
  it("allows_vault_deposit (the vault pulling USDC from the viewer is a sub-invocation)", () => {
    const [tip] = calls.tip(1n, 1_000_000n, "gg");
    const func = fromCall(tip!);
    const verdict = check(func, [entry(rootOf(func, [usdTransfer(1_000_000n)]))]);
    expect(verdict).toEqual({ ok: true, deploy: false, accounts: [WALLET] });
  });

  it("allows an XLM tip, whose sub-invocation is the XLM SAC transfer", () => {
    const [tip] = calls.tipXlm(1n, 100_000_000n, "");
    const func = fromCall(tip!);
    const sub = invocation(CONTRACTS.xlm, "transfer", [addr(WALLET), addr(CONTRACTS.vault), i128(100_000_000n)]);
    expect(check(func, [entry(rootOf(func, [sub]), "v2")]).ok).toBe(true);
  });

  it("allows a call anyone may make, with no authorization at all", () => {
    const [resolve] = calls.resolveJuryCase(3n);
    expect(check(fromCall(resolve!), [])).toEqual({ ok: true, deploy: false, accounts: [] });
  });

  it("rejects_unknown_contract", () => {
    const func = hostFunction(STRANGER, "deposit", [addr(WALLET)]);
    expect(check(func, [entry(rootOf(func))])).toMatchObject({ ok: false, status: 403, reason: expect.stringMatching(/not a jagomoko contract/) });
  });

  it("rejects_token_transfer_direct (MockUSDC and the XLM SAC)", () => {
    for (const token of [CONTRACTS.usd, CONTRACTS.xlm]) {
      const func = hostFunction(token, "transfer", [addr(WALLET), addr(ATTACKER), i128(5_000_000n)]);
      expect(check(func, [entry(rootOf(func))])).toMatchObject({ ok: false, status: 403, reason: expect.stringMatching(/not a jagomoko contract/) });
    }
    for (const method of ["approve", "burn"]) {
      const func = hostFunction(CONTRACTS.usd, method, [addr(WALLET), i128(1n)]);
      expect(check(func, [entry(rootOf(func))]).ok).toBe(false);
    }
  });

  it("rejects_unlisted_method", () => {
    for (const [contract, method] of [
      [CONTRACTS.vault, "set_strategy"],
      [CONTRACTS.registry, "upgrade"],
      [CONTRACTS.character, "set_admin"],
    ] as const) {
      const func = hostFunction(contract, method, [addr(WALLET)]);
      expect(check(func, [entry(rootOf(func))])).toMatchObject({ ok: false, status: 403, reason: expect.stringMatching(/not allowed/) });
    }
  });

  it("allows a method only on the contract that has it", () => {
    // `claim` is fine on quests, battles and the faucet, never on the vault; `mint` only on character
    expect(check(hostFunction(CONTRACTS.vault, "claim", [addr(WALLET)]), []).ok).toBe(false);
    expect(check(hostFunction(CONTRACTS.jury, "mint", [addr(WALLET)]), []).ok).toBe(false);
    expect(check(hostFunction(CONTRACTS.practiceFaucet, "claim", [addr(WALLET)]), []).ok).toBe(true);
  });

  it("rejects a token transfer at an auth entry's root, even when the invocation itself is allowed", () => {
    const [enlist] = calls.enlist();
    const func = fromCall(enlist!);
    const stray = invocation(CONTRACTS.usd, "transfer", [addr(WALLET), addr(ATTACKER), i128(5_000_000n)]);
    expect(check(func, [entry(rootOf(func)), entry(stray)])).toMatchObject({ ok: false, status: 403, reason: expect.stringMatching(/auth/) });
    const xlmStray = invocation(CONTRACTS.xlm, "approve", [addr(WALLET), addr(ATTACKER), i128(1n), nativeToScVal(9, { type: "u32" })]);
    expect(check(func, [entry(xlmStray)]).ok).toBe(false);
  });

  it("rejects a token approve or burn inside the authorized tree", () => {
    const [tip] = calls.tip(1n, 1_000_000n, "");
    const func = fromCall(tip!);
    for (const method of ["approve", "burn", "set_admin"]) {
      const sub = invocation(CONTRACTS.usd, method, [addr(WALLET), i128(1n)]);
      expect(check(func, [entry(rootOf(func, [sub]))])).toMatchObject({ ok: false, status: 403 });
    }
    // nested deeper is no better
    const deep = invocation(CONTRACTS.quests, "back", [addr(WALLET)], [invocation(CONTRACTS.xlm, "burn", [addr(WALLET), i128(1n)])]);
    expect(check(func, [entry(rootOf(func, [deep]))]).ok).toBe(false);
  });

  it("rejects a sub-invocation of a contract outside jagomoko", () => {
    const [tip] = calls.tip(1n, 1_000_000n, "");
    const func = fromCall(tip!);
    const sub = invocation(STRANGER, "transfer", [addr(WALLET), addr(ATTACKER), i128(1n)]);
    expect(check(func, [entry(rootOf(func, [sub]))])).toMatchObject({ ok: false, status: 403 });
  });

  it("rejects source-account credentials (they would authorize as the relayer's own account)", () => {
    const [enlist] = calls.enlist();
    const func = fromCall(enlist!);
    expect(check(func, [entry(rootOf(func), "source")])).toMatchObject({ ok: false, status: 403, reason: expect.stringMatching(/source-account/) });
  });

  it("rejects malformed XDR with 400", () => {
    expect(checkRelayRequest("not xdr", [], CONTRACTS)).toMatchObject({ ok: false, status: 400 });
    const [enlist] = calls.enlist();
    expect(checkRelayRequest(fromCall(enlist!).toXdr("base64"), ["AAAA"], CONTRACTS)).toMatchObject({ ok: false, status: 400 });
    // a valid entry is not a host function
    expect(checkRelayRequest(entry(rootOf(fromCall(enlist!))), [], CONTRACTS)).toMatchObject({ ok: false, status: 400 });
  });

  it("rejects other host functions, such as a WASM upload", () => {
    const upload = xdr.HostFunction.hostFunctionTypeUploadContractWasm(new Uint8Array([0, 97, 115, 109]));
    expect(check(upload, [])).toMatchObject({ ok: false, status: 403 });
  });

  it("refuses everything for a contract set with nothing deployed", () => {
    const empty = Object.fromEntries(Object.keys(CONTRACTS).map((k) => [k, ""])) as unknown as Contracts;
    const [enlist] = calls.enlist();
    expect(check(fromCall(enlist!), [], empty).ok).toBe(false);
  });
});

describe("relay policy: wallet deploys", () => {
  it("allows_wallet_deploy_with_known_wasm", () => {
    const { func, auth } = deploy();
    expect(check(func, auth)).toEqual({ ok: true, deploy: true, accounts: [] });
  });

  it("rejects another WASM, another deployer, another verifier or a mismatched salt", () => {
    const cases = [
      deploy({ wasm: "84".repeat(32) }),
      deploy({ deployer: ATTACKER, authDeployer: ATTACKER }),
      deploy({ verifier: STRANGER }),
      deploy({ salt: new Uint8Array(32).fill(1) }),
      deploy({ signers: 2 }),
      deploy({ policies: true }),
    ];
    for (const { func, auth } of cases) expect(check(func, auth)).toMatchObject({ ok: false, status: 403 });
  });

  it("bounds the credential id by the account's 256-byte key-data limit: 1..=191 bytes after the key", () => {
    const longest = deploy({ credentialId: new Uint8Array(191).fill(1) });
    expect(check(longest.func, longest.auth).ok).toBe(true);
    for (const size of [192, 12_000]) {
      const { func, auth } = deploy({ credentialId: new Uint8Array(size).fill(1) });
      expect(check(func, auth)).toMatchObject({ ok: false, status: 403, reason: expect.stringMatching(/credential id/) });
    }
  });

  it("requires an uncompressed P-256 point on the curve as the key", () => {
    const compressed = new Uint8Array([2, ...PUBLIC_KEY.slice(1)]);
    const offCurve = new Uint8Array([4, ...new Uint8Array(64).fill(3)]);
    for (const publicKey of [compressed, offCurve]) {
      const { func, auth } = deploy({ publicKey });
      expect(check(func, auth)).toMatchObject({ ok: false, status: 403, reason: expect.stringMatching(/P-256/) });
    }
  });

  it("rejects a CreateContract (v1) host function, even with the account WASM", () => {
    const { func } = deploy();
    if (func.type !== "hostFunctionTypeCreateContractV2") throw new Error("unexpected host function");
    const v1 = xdr.HostFunction.hostFunctionTypeCreateContract(
      new xdr.CreateContractArgs({ contractIdPreimage: func.createContractV2.contractIdPreimage, executable: func.createContractV2.executable }),
    );
    const root = new xdr.SorobanAuthorizedInvocation({
      function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeCreateContractHostFn(v1.createContract),
      subInvocations: [],
    });
    expect(check(v1, [entry(root, "address", SHARED_DEPLOYER)])).toMatchObject({ ok: false, status: 403, reason: expect.stringMatching(/only jagomoko calls/) });
  });

  it("rejects deploy authorization that does more than the deploy", () => {
    const sub = deploy({ subs: true });
    expect(check(sub.func, sub.auth)).toMatchObject({ ok: false, status: 403 });
    const twice = deploy();
    expect(check(twice.func, [...twice.auth, ...twice.auth])).toMatchObject({ ok: false, status: 403 });
    const otherSigner = deploy({ authDeployer: ATTACKER });
    expect(check(otherSigner.func, otherSigner.auth)).toMatchObject({ ok: false, status: 403 });
  });
});

describe("ALLOWED_METHODS cannot drift from calls.ts", () => {
  // one sample call per builder; the key list must match createCalls exactly, so a new builder fails here
  const sample: { [K in keyof CallBuilders]: (b: CallBuilders) => Call[] } = {
    faucet: (b) => b.faucet(),
    mintCharacter: (b) => b.mintCharacter("Knight", "Alice"),
    tip: (b) => b.tip(1n, 1n, ""),
    tipXlm: (b) => b.tipXlm(1n, 1n, ""),
    backQuest: (b) => b.backQuest(1n, 1n),
    joinBattle: (b) => b.joinBattle(1n, 0, 1n, false),
    claimQuest: (b) => b.claimQuest(1n),
    claimBattle: (b) => b.claimBattle(1n),
    disputeQuest: (b) => b.disputeQuest(1n),
    resolveJuryCase: (b) => b.resolveJuryCase(1n),
    enlist: (b) => b.enlist(),
    leaveJury: (b) => b.leaveJury(),
    voteJury: (b) => b.voteJury(1n, "yes"),
    voteProposal: (b) => b.voteProposal(1n, true),
    proposeSpend: (b) => b.proposeSpend(1n, WALLET, 1n, "a good reason"),
    proposeAllocation: (b) => b.proposeAllocation(1n, 100, "a good reason"),
    executeProposal: (b) => b.executeProposal(1n),
    rebalanceTreasury: (b) => b.rebalanceTreasury(1n),
    rebalancePool: (b) => b.rebalancePool(),
    setPoolMix: (b) => b.setPoolMix(100),
    registerCreator: (b) => b.registerCreator("handle", { creatorBps: 9000, treasuryBps: 500, communityBps: 500 }),
    queueSplit: (b) => b.queueSplit(1n, { creatorBps: 9000, treasuryBps: 500, communityBps: 500 }),
    applySplit: (b) => b.applySplit(1n),
    setModerator: (b) => b.setModerator(1n, WALLET, true),
    createQuest: (b) => b.createQuest(1n, "title", 1n),
    createBattle: (b) => b.createBattle(1n, "q", "a", "b", 1n, false),
    proposeQuestOutcome: (b) => b.proposeQuestOutcome(1n, true, "https://x.y"),
    proposeBattleOutcome: (b) => b.proposeBattleOutcome(1n, true, "https://x.y"),
    finalizeQuest: (b) => b.finalizeQuest(1n),
    finalizeBattle: (b) => b.finalizeBattle(1n),
    withdrawEarnings: (b) => b.withdrawEarnings(1n, WALLET),
    withdrawCreator: (b) => b.withdrawCreator(1n, CONTRACTS.xlm, WALLET),
    createBounty: (b) => b.createBounty(1n, "title", 1n, 1n, 2n),
    askCommunity: (b) => b.askCommunity(1n, 1n, "a good reason"),
    fundBounty: (b) => b.fundBounty(1n, 1n),
    returnPayout: (b) => b.returnPayout(1n),
    submitClip: (b) => b.submitClip(1n, "https://x.y"),
    voteClip: (b) => b.voteClip(1n),
    hideClip: (b) => b.hideClip(1n, true),
    finalizeBounty: (b) => b.finalizeBounty(1n),
  };

  it("samples every builder", () => {
    expect(Object.keys(sample).sort()).toEqual(Object.keys(calls).sort());
  });

  it("allows every builder's method, and nothing else", () => {
    const keyOf = new Map(Object.entries(CONTRACTS).map(([k, v]) => [v, k]));
    const built = new Set<string>();
    for (const make of Object.values(sample)) {
      for (const call of make(calls)) {
        built.add(`${keyOf.get(call.contract)}.${call.method}`);
        // and the policy itself lets it through
        expect(check(fromCall(call), []).ok, `${call.method}`).toBe(true);
      }
    }
    const allowed = new Set(Object.entries(ALLOWED_METHODS).flatMap(([k, methods]) => methods.map((m) => `${k}.${m}`)));
    expect([...allowed].sort()).toEqual([...built].sort());
  });
});
