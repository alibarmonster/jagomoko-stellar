import { describe, expect, it } from "vitest";
import { authStep } from "./auth-step";

const base = { ready: true, signedIn: false, hasCharacter: false, hasGold: false };

describe("authStep", () => {
  it("asks for a passkey first", () => {
    expect(authStep(base)).toBe("passkey");
    // before the session is restored the form still shows (its button waits)
    expect(authStep({ ...base, ready: false })).toBe("passkey");
  });

  it("waits on the account after the passkey instead of flashing back to the passkey step", () => {
    expect(authStep({ ...base, signedIn: true, ready: false })).toBe("loading");
  });

  it("then a role and a name, practice gold, and done", () => {
    expect(authStep({ ...base, signedIn: true })).toBe("role");
    expect(authStep({ ...base, signedIn: true, hasCharacter: true })).toBe("gold");
    expect(authStep({ ...base, signedIn: true, hasCharacter: true, hasGold: true })).toBe("done");
  });
});
