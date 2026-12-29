import { describe, expect, it } from "vitest";
import { siteOrigins } from "./origin";

// what the standalone server in Docker passes as request.url, whatever the browser asked for
const at = (headers: Record<string, string>, url = "http://0.0.0.0:3000/api/profile") => new Request(url, { headers });

describe("siteOrigins", () => {
  it("uses the host the browser asked for, not the address the server listens on", () => {
    expect(siteOrigins(at({ host: "localhost:3000" }), "")).toEqual(["http://localhost:3000"]);
  });

  it("is https on a public host, with or without proxy headers", () => {
    expect(siteOrigins(at({ host: "play.example" }), "")).toEqual(["https://play.example"]);
    expect(siteOrigins(at({ host: "web:3000", "x-forwarded-host": "play.example", "x-forwarded-proto": "https" }), "")).toContain("https://play.example");
    expect(siteOrigins(at({ host: "play.example", "x-forwarded-proto": "http" }), "")).toEqual(["https://play.example"]);
  });

  it("does not take a host that only starts with localhost for the local one", () => {
    expect(siteOrigins(at({ host: "localhost.evil.example" }), "")).toEqual(["https://localhost.evil.example"]);
  });

  it("adds the configured site address and ignores values that are not addresses", () => {
    expect(siteOrigins(at({ host: "localhost:3000" }), "https://play.example/")).toEqual(["http://localhost:3000", "https://play.example"]);
    expect(siteOrigins(at({ host: "localhost:3000" }), "nope")).toEqual(["http://localhost:3000"]);
  });

  it("falls back to the request's address without a Host header", () => {
    expect(siteOrigins(at({}, "http://localhost:3000/api/profile"), "")).toEqual(["http://localhost:3000"]);
  });
});
