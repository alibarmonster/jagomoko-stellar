import { afterEach, describe, expect, it, vi } from "vitest";
import { GET } from "./route";

const KEY = "sk-test-channels-0123456789";

afterEach(() => vi.unstubAllEnvs());

describe("GET /api/relay", () => {
  it("says whether transactions are on, without revealing the key", async () => {
    vi.stubEnv("CHANNELS_API_KEY", KEY);
    const res = await GET();
    expect(res.status).toBe(200);
    expect(res.headers.get("cache-control")).toBe("no-store");
    const text = await res.text();
    expect(JSON.parse(text)).toEqual({ configured: true });
    expect(text).not.toContain(KEY);
  });

  it("is off with no key, or a blank one", async () => {
    vi.stubEnv("CHANNELS_API_KEY", "");
    expect(await (await GET()).json()).toEqual({ configured: false });
    vi.stubEnv("CHANNELS_API_KEY", "   ");
    expect(await (await GET()).json()).toEqual({ configured: false });
  });
});
