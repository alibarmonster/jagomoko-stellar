import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Address, nativeToScVal, Operation, StrKey, xdr } from "@stellar/stellar-sdk";
import { createCalls } from "../chain/calls";
import { CONTRACTS } from "../chain/config";
import { deriveWalletAddress } from "../wallet/kit-config";
import { RateLimiter } from "./ratelimit";
import { relay, type RelayContext } from "./relay-proxy";

// Only Channels is mocked: everything else (XDR, policy, limits) is real.
const channels = vi.hoisted(() => ({ configs: [] as unknown[], submitSorobanTransaction: vi.fn() }));

vi.mock("@openzeppelin/relayer-plugin-channels", () => {
  class PluginExecutionError extends Error {
    readonly category = "execution";
    constructor(
      message: string,
      readonly errorDetails?: { code?: string; details?: unknown },
    ) {
      super(message);
    }
  }
  class PluginTransportError extends Error {
    readonly category = "transport";
    constructor(
      message: string,
      readonly statusCode?: number,
    ) {
      super(message);
    }
  }
  class ChannelsClient {
    constructor(config: unknown) {
      channels.configs.push(config);
    }
    submitSorobanTransaction = channels.submitSorobanTransaction;
  }
  return { ChannelsClient, PluginExecutionError, PluginTransportError };
});

const { PluginExecutionError, PluginTransportError } = await import("@openzeppelin/relayer-plugin-channels");

const WALLET = deriveWalletAddress(new TextEncoder().encode("relay-proxy-test"));
const HASH = "ab".repeat(32);
const KEY = "unit-test-channels-key-0123456789";
const ENV = { CHANNELS_BASE_URL: "https://channels.openzeppelin.com/testnet", CHANNELS_API_KEY: KEY };

function enlistRequest(wallet = WALLET) {
  const [call] = createCalls(CONTRACTS, wallet).enlist();
  const body = Operation.invokeContractFunction({ contract: call!.contract, function: call!.method, args: call!.args }).body;
  if (body.type !== "invokeHostFunction") throw new Error("unexpected operation");
  const func = body.invokeHostFunctionOp.hostFunction;
  if (func.type !== "hostFunctionTypeInvokeContract") throw new Error("unexpected host function");
  const auth = new xdr.SorobanAuthorizationEntry({
    credentials: xdr.SorobanCredentials.sorobanCredentialsAddress(
      new xdr.SorobanAddressCredentials({
        address: Address.fromString(wallet).toScAddress(),
        nonce: xdr.Int64.fromString("1"),
        signatureExpirationLedger: 1000,
        signature: xdr.ScVal.scvVoid(),
      }),
    ),
    rootInvocation: new xdr.SorobanAuthorizedInvocation({
      function: xdr.SorobanAuthorizedFunction.sorobanAuthorizedFunctionTypeContractFn(func.invokeContract),
      subInvocations: [],
    }),
  });
  return { func: func.toXdr("base64"), auth: [auth.toXdr("base64")] };
}

function transferRequest() {
  const body = Operation.invokeContractFunction({
    contract: CONTRACTS.usd,
    function: "transfer",
    args: [new Address(WALLET).toScVal(), new Address(StrKey.encodeContract(new Uint8Array(32).fill(4))).toScVal(), nativeToScVal(1n, { type: "i128" })],
  }).body;
  if (body.type !== "invokeHostFunction") throw new Error("unexpected operation");
  return { func: body.invokeHostFunctionOp.hostFunction.toXdr("base64"), auth: [] };
}

let ctx: RelayContext;
beforeEach(() => {
  channels.configs.length = 0;
  channels.submitSorobanTransaction.mockReset();
  channels.submitSorobanTransaction.mockResolvedValue({ transactionId: "tx-1", hash: HASH, status: "confirmed" });
  ctx = {
    ip: "203.0.113.7",
    contracts: CONTRACTS,
    limits: { byClient: new RateLimiter(5, 60_000), byAccount: new RateLimiter(3, 60_000), deploys: new RateLimiter(2, 3_600_000) },
  };
});
afterEach(() => vi.restoreAllMocks());

const read = async (res: Response) => ({ status: res.status, body: (await res.json()) as Record<string, unknown>, headers: res.headers });

describe("relay", () => {
  it("forwards_func_and_auth_to_channels, and answers in the shape smart-account-kit reads", async () => {
    const request = enlistRequest();
    const { status, body } = await read(await relay(request, ENV, ctx));
    expect(status).toBe(200);
    // RelayerClient (smart-account-kit dist/relayer.js) wants success: true and data.hash
    expect(body).toEqual({ success: true, data: { transactionId: "tx-1", hash: HASH, status: "confirmed" } });
    expect(channels.configs).toEqual([{ baseUrl: ENV.CHANNELS_BASE_URL, apiKey: KEY, timeout: expect.any(Number) }]);
    expect(channels.submitSorobanTransaction).toHaveBeenCalledTimes(1);
    expect(channels.submitSorobanTransaction).toHaveBeenCalledWith({ func: request.func, auth: request.auth });
  });

  it("403_on_policy_reject, before Channels or the key is touched", async () => {
    const { status, body } = await read(await relay(transferRequest(), ENV, ctx));
    expect(status).toBe(403);
    expect(body).toMatchObject({ success: false, code: "POLICY_REJECTED", error: expect.stringMatching(/not a jagomoko contract/) });
    expect(channels.configs).toHaveLength(0);
    expect(channels.submitSorobanTransaction).not.toHaveBeenCalled();
  });

  it("400 on malformed XDR or body", async () => {
    expect((await relay({ func: "nope", auth: [] }, ENV, ctx)).status).toBe(400);
    expect((await relay({ func: 1, auth: [] }, ENV, ctx)).status).toBe(400);
    expect((await relay({ func: "AAAA", auth: "x" }, ENV, ctx)).status).toBe(400);
    expect((await relay(null, ENV, ctx)).status).toBe(400);
    expect(channels.submitSorobanTransaction).not.toHaveBeenCalled();
  });

  it("refuses a signed envelope ({ xdr }): the relay only builds its own transactions", async () => {
    const { status, body } = await read(await relay({ xdr: "AAAA" }, ENV, ctx));
    expect(status).toBe(403);
    expect(body.code).toBe("POLICY_REJECTED");
    expect(channels.submitSorobanTransaction).not.toHaveBeenCalled();
  });

  it("429_when_rate_limited, per client", async () => {
    for (let i = 0; i < 5; i++) expect((await relay(enlistRequest(deriveWalletAddress(new Uint8Array([i]))), ENV, ctx)).status).toBe(200);
    const { status, body, headers } = await read(await relay(enlistRequest(), ENV, ctx));
    expect(status).toBe(429);
    expect(body).toMatchObject({ success: false, code: "RATE_LIMITED" });
    expect(Number(headers.get("retry-after"))).toBeGreaterThan(0);
    expect(channels.submitSorobanTransaction).toHaveBeenCalledTimes(5);
  });

  it("429 per account, across clients", async () => {
    for (let i = 0; i < 3; i++) expect((await relay(enlistRequest(), ENV, { ...ctx, ip: `198.51.100.${i}` })).status).toBe(200);
    expect((await relay(enlistRequest(), ENV, { ...ctx, ip: "198.51.100.99" })).status).toBe(429);
  });

  it("503 without CHANNELS_API_KEY: a clear message, no crash, nothing sent", async () => {
    for (const env of [{}, { CHANNELS_API_KEY: "" }, { CHANNELS_API_KEY: "   " }]) {
      const { status, body } = await read(await relay(enlistRequest(), env, ctx));
      expect(status).toBe(503);
      expect(body).toMatchObject({ success: false, code: "RELAY_NOT_CONFIGURED", error: expect.stringMatching(/CHANNELS_API_KEY/) });
    }
    expect(channels.configs).toHaveLength(0);
  });

  it("defaults the base URL to the testnet Channels service", async () => {
    await relay(enlistRequest(), { CHANNELS_API_KEY: KEY }, ctx);
    expect(channels.configs[0]).toMatchObject({ baseUrl: "https://channels.openzeppelin.com/testnet" });
  });

  it("passes a contract failure through, so the browser can name the error", async () => {
    channels.submitSorobanTransaction.mockRejectedValue(
      new PluginExecutionError("Simulation failed: HostError: Error(Contract, #12)", { code: "SIMULATION_FAILED" }),
    );
    const { status, body } = await read(await relay(enlistRequest(), ENV, ctx));
    expect(status).toBe(400);
    expect(body).toEqual({ success: false, code: "SIMULATION_FAILED", error: "Simulation failed: HostError: Error(Contract, #12)" });
  });

  it("maps fee budget, pool and timeout failures to their Channels codes", async () => {
    const cases: [Error, number, string][] = [
      [new PluginExecutionError("Transaction fee (120 stroops) exceeds remaining budget (5 stroops). Consumed: 9/10 stroops.", { code: "FEE_LIMIT_EXCEEDED" }), 503, "FEE_LIMIT_EXCEEDED"],
      [new PluginExecutionError("Too many transactions queued. Please try again later", { code: "POOL_CAPACITY" }), 503, "POOL_CAPACITY"],
      [new PluginExecutionError("Transaction wait timeout. It may still submit.", { code: "WAIT_TIMEOUT" }), 504, "WAIT_TIMEOUT"],
    ];
    for (const [error, expectedStatus, code] of cases) {
      channels.submitSorobanTransaction.mockRejectedValueOnce(error);
      const { status, body } = await read(await relay(enlistRequest(deriveWalletAddress(new TextEncoder().encode(code))), ENV, { ...ctx, ip: code }));
      expect(status).toBe(expectedStatus);
      expect(body).toEqual({ success: false, code, error: error.message });
    }
  });

  it("never leaks the key: a rejected key becomes 503, transport errors are not echoed", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    channels.submitSorobanTransaction.mockRejectedValueOnce(new PluginTransportError(`HTTP 401 for key ${KEY}`, 401));
    let res = await read(await relay(enlistRequest(), ENV, ctx));
    expect(res.status).toBe(503);
    expect(res.body.code).toBe("RELAY_UNAUTHORIZED");
    expect(JSON.stringify(res.body)).not.toContain(KEY);

    channels.submitSorobanTransaction.mockRejectedValueOnce(new PluginTransportError(`connect ECONNREFUSED (${KEY})`, 502));
    res = await read(await relay(enlistRequest(deriveWalletAddress(new Uint8Array([7]))), ENV, ctx));
    expect(res.status).toBe(502);
    expect(res.body.code).toBe("RELAY_UNAVAILABLE");
    expect(JSON.stringify(res.body)).not.toContain(KEY);

    channels.submitSorobanTransaction.mockRejectedValueOnce(new PluginExecutionError(`odd failure mentioning ${KEY}`, { code: "INVALID_PARAMS" }));
    res = await read(await relay(enlistRequest(deriveWalletAddress(new Uint8Array([8]))), ENV, ctx));
    expect(JSON.stringify(res.body)).not.toContain(KEY);

    channels.submitSorobanTransaction.mockRejectedValueOnce(new Error(`boom ${KEY}`));
    res = await read(await relay(enlistRequest(deriveWalletAddress(new Uint8Array([9]))), ENV, { ...ctx, ip: "other" }));
    expect(res.status).toBe(502);
    expect(JSON.stringify(res.body)).not.toContain(KEY);
    for (const args of error.mock.calls) expect(JSON.stringify(args)).not.toContain(KEY);
  });

  it("502 when Channels answers without a transaction hash", async () => {
    channels.submitSorobanTransaction.mockResolvedValueOnce({ transactionId: "tx-2", hash: null, status: "pending" });
    const { status, body } = await read(await relay(enlistRequest(), ENV, ctx));
    expect(status).toBe(502);
    expect(body.success).toBe(false);
  });
});
