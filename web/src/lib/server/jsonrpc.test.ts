import { describe, expect, it } from "vitest";
import { clientKey, trustsProxy } from "./jsonrpc";

const req = (headers: Record<string, string>) => new Request("http://localhost/api/relay", { headers });

describe("clientKey: whose rate-limit bucket a request counts against", () => {
  it("without a trusted proxy, forwarded headers are ignored (a client could rotate them)", () => {
    const env = {};
    expect(trustsProxy(env)).toBe(false);
    const a = clientKey(req({ "x-forwarded-for": "1.1.1.1" }), env);
    const b = clientKey(req({ "x-forwarded-for": "2.2.2.2", "x-real-ip": "3.3.3.3" }), env);
    const c = clientKey(req({}), env);
    expect(a).toBe(b);
    expect(b).toBe(c);
  });

  it("TRUST_PROXY=true: the hop the proxy in front added (the last one), not what the client wrote", () => {
    const env = { TRUST_PROXY: "true" };
    expect(trustsProxy(env)).toBe(true);
    expect(clientKey(req({ "x-forwarded-for": "6.6.6.6, 1.1.1.1" }), env)).toBe("1.1.1.1");
    expect(clientKey(req({ "x-forwarded-for": "6.6.6.6, 7.7.7.7 , 2.2.2.2" }), env)).toBe("2.2.2.2");
    expect(clientKey(req({ "x-forwarded-for": "1.1.1.1" }), env)).not.toBe(clientKey(req({ "x-forwarded-for": "2.2.2.2" }), env));
    // trusted but no header: one shared bucket rather than a bypass
    expect(clientKey(req({}), env)).toBe(clientKey(req({}), {}));
  });

  it("trusts the proxy by default on Vercel, unless TRUST_PROXY=false says otherwise", () => {
    expect(trustsProxy({ VERCEL: "1" })).toBe(true);
    expect(trustsProxy({ VERCEL: "1", TRUST_PROXY: "false" })).toBe(false);
    expect(trustsProxy({ TRUST_PROXY: "1" })).toBe(true);
    expect(trustsProxy({ TRUST_PROXY: "no" })).toBe(false);
  });
});
