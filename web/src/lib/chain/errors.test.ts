import { describe, expect, it } from "vitest";
import { StrKey } from "@stellar/stellar-sdk";
import { CONTRACTS } from "./config";
import { FriendlyError, friendlyError, GENERIC_ERROR, RELAY_OFF } from "./errors";

const REVERTED = "That didn't go through. Check the details and try again.";

/** A failed simulation as the RPC words it: the host error, then the diagnostic log (newest first). */
function simulationError(code: number, origin: string, entry = origin, fn = "call") {
  return [
    `HostError: Error(Contract, #${code})`,
    "",
    "Event log (newest first):",
    `   0: [Diagnostic Event] contract:${entry}, topics:[error, Error(Contract, #${code})], data:"escalating error to VM trap from failed host function call: call"`,
    `   1: [Diagnostic Event] contract:${origin}, topics:[error, Error(Contract, #${code})], data:"contract call failed"`,
    `   2: [Diagnostic Event] topics:[fn_call, ${entry}, ${fn}], data:[GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF, 1]`,
  ].join("\n");
}

describe("friendlyError: contract errors, per contract", () => {
  it("maps_split_vault_price_stale", () => {
    expect(friendlyError(new Error(simulationError(14, CONTRACTS.vault, CONTRACTS.vault, "tip_xlm")))).toBe(
      "The XLM price is out of date. Try again in a few minutes, or tip in USDC.",
    );
  });

  it("reads the same code differently on another contract", () => {
    // #14 is NotCreator on the registry, PriceStale on the vault
    expect(friendlyError(new Error(simulationError(14, CONTRACTS.registry)))).toBe("Only the creator can do that.");
    expect(friendlyError(new Error(simulationError(12, CONTRACTS.quests)))).toBe("Backing is closed for this quest.");
    expect(friendlyError(new Error(simulationError(12, CONTRACTS.character)))).toBe("Create your character first.");
  });

  it("names the contract the error came from, not the one that was called", () => {
    // the vault called the XLM token, which ran out of balance
    expect(friendlyError(new Error(simulationError(10, CONTRACTS.xlm, CONTRACTS.vault, "tip_xlm")))).toBe("You need more XLM for that.");
  });

  it("uses the contract a read was sent to when the text names none", () => {
    const e = Object.assign(new Error("HostError: Error(Contract, #10)"), { contractId: CONTRACTS.practiceFaucet });
    expect(friendlyError(e)).toBe("Practice gold is on cooldown. You can claim more in about an hour.");
    const nested = Object.assign(new Error("The transaction failed."), { cause: e });
    expect(friendlyError(nested)).toBe("Practice gold is on cooldown. You can claim more in about an hour.");
  });

  it("prefers the origin contract in the text over the contractId a submission is tagged with", () => {
    // send() tags a failed submission with the contract it called (the vault); the log names the XLM token
    const e = Object.assign(new Error(simulationError(10, CONTRACTS.xlm, CONTRACTS.vault, "tip_xlm")), { contractId: CONTRACTS.vault });
    expect(friendlyError(e)).toBe("You need more XLM for that.");
  });

  it("explains the resolver and common codes every contract shares", () => {
    expect(friendlyError(new Error(simulationError(4, CONTRACTS.quests)))).toBe("The dispute window is still open. Try again when it ends.");
    expect(friendlyError(new Error(simulationError(5, CONTRACTS.battles)))).toBe("The window to dispute this has closed.");
    expect(friendlyError(new Error("HostError: Error(Contract, #1)"))).toBe("You can't do that.");
  });

  it("covers the XLM tip limits and price checks", () => {
    expect(friendlyError(new Error(simulationError(13, CONTRACTS.vault)))).toMatch(/XLM tips are paused/);
    expect(friendlyError(new Error(simulationError(15, CONTRACTS.vault)))).toMatch(/XLM tips are paused/);
    expect(friendlyError(new Error(simulationError(16, CONTRACTS.vault)))).toBe("Tips start at $1.");
    expect(friendlyError(new Error(simulationError(17, CONTRACTS.vault)))).toBe("Tips go up to $100 each.");
  });

  it("speaks of practice gold when the test token runs out", () => {
    expect(friendlyError(new Error(simulationError(11, CONTRACTS.usd)))).toBe("You need more practice gold for that.");
  });

  it("without a contract, uses a code only when every contract agrees on its meaning", () => {
    // #10 means something different on almost every contract
    expect(friendlyError(new Error("HostError: Error(Contract, #10)"))).toBe(REVERTED);
  });

  it("an unknown contract falls back to the plain sentence", () => {
    const stranger = StrKey.encodeContract(Buffer.alloc(32, 99));
    expect(friendlyError(new Error(simulationError(14, stranger)))).toBe(REVERTED);
  });

  it("never leaks jargon", () => {
    const text = friendlyError(new Error("HostError: Error(WasmVm, InvalidAction)"));
    expect(text).toBe(REVERTED);
    expect(text).not.toMatch(/host|wasm|contract|#/i);
  });
});

describe("friendlyError: passkeys, relay and network", () => {
  it("treats a cancelled passkey prompt as a cancel, not an error", () => {
    expect(friendlyError(new DOMException("The operation either timed out or was not allowed.", "NotAllowedError"))).toBe("Cancelled.");
    expect(friendlyError(Object.assign(new Error("x"), { name: "NotAllowedError" }))).toBe("Cancelled.");
    expect(friendlyError(new Error("User rejected the request."))).toBe("Cancelled.");
  });

  it("says when the browser can't use passkeys", () => {
    expect(friendlyError(new DOMException("WebAuthn is not supported", "NotSupportedError"))).toBe(
      "This browser can't use passkeys. Try Chrome, Safari or Edge.",
    );
  });

  it("hides relayer and fee problems behind one sentence", () => {
    const expected = "We couldn't cover the network fee just now. Try again in a moment.";
    expect(friendlyError(new Error("relay: 503 Service Unavailable"))).toBe(expected);
    expect(friendlyError(new Error("Channels: no channel account available"))).toBe(expected);
    expect(friendlyError(new Error("txInsufficientFee"))).toBe(expected);
  });

  it("knows the real Channels and relay failures", () => {
    const fee = "We couldn't cover the network fee just now. Try again in a moment.";
    // lib/server/relay-proxy.ts messages and the Channels plugin's own (dist/plugin/fee-tracking.js, pool.js, submit.js)
    expect(friendlyError(new Error("The fee relay refused this server's credentials"))).toBe(fee);
    expect(friendlyError(new Error("Transaction fee (120 stroops) exceeds remaining budget (5 stroops). Consumed: 9/10 stroops."))).toBe(fee);
    expect(friendlyError(new Error("Too many transactions queued. Please try again later"))).toBe("That didn't go through. Try again in a moment.");
    expect(friendlyError(new Error("Auth entry signatureExpirationLedger too close to current ledger (expires in 3 ledgers, minimum 10 required)"))).toBe(
      "That didn't go through. Try again in a moment.",
    );
    expect(friendlyError(new Error("Transaction wait timeout. It may still submit."))).toBe(
      "This is taking longer than usual. Check again in a minute before you try again.",
    );
    expect(friendlyError(new Error("Rate limit exceeded for this account"))).toBe("Slow down a little, then try again.");
  });

  it("a relay that is switched off or refuses the call is not a 'try again'", () => {
    // lib/server/relay-proxy.ts: 503 RELAY_NOT_CONFIGURED and 403 POLICY_REJECTED, as the kit hands them on
    const off = "Transactions are off on this server. Add CHANNELS_API_KEY to turn them on (see the README).";
    expect(RELAY_OFF).toBe(off);
    expect(friendlyError(new Error("The fee relay is not configured on this server (CHANNELS_API_KEY is not set)"))).toBe(off);
    expect(friendlyError(new Error("RELAY_NOT_CONFIGURED"))).toBe(off);
    const refused = "The app doesn't cover the fee for this action, so it wasn't sent.";
    expect(friendlyError(new Error("Not covered by the relay: the invocation calls usd.transfer"))).toBe(refused);
    expect(friendlyError(new Error("POLICY_REJECTED: Not covered by the relay: only { func, auth } submissions are relayed"))).toBe(refused);
    for (const message of [off, refused]) expect(message).not.toMatch(/try again/i);
  });

  it("matches the word channel only as a word", () => {
    expect(friendlyError(new Error("exchannels misconfigured"))).toBe(GENERIC_ERROR);
    expect(friendlyError(new Error("no channel account available"))).toBe("We couldn't cover the network fee just now. Try again in a moment.");
  });

  it("asks for a retry when the transaction lost a race", () => {
    expect(friendlyError(new Error("txBadSeq"))).toBe("That didn't go through. Try again in a moment.");
    expect(friendlyError(new Error("tx_too_late"))).toBe("That didn't go through. Try again in a moment.");
  });

  it("covers rate limits and offline", () => {
    expect(friendlyError(new Error("HTTP 429 Too Many Requests"))).toBe("Slow down a little, then try again.");
    expect(friendlyError(new TypeError("Failed to fetch"))).toBe("Can't reach the network. Check your connection and try again.");
  });

  it("falls back to a generic sentence, for anything", () => {
    expect(friendlyError(new Error("weird"))).toBe(GENERIC_ERROR);
    expect(friendlyError(undefined)).toBe(GENERIC_ERROR);
    expect(friendlyError(null)).toBe(GENERIC_ERROR);
    expect(friendlyError({})).toBe(GENERIC_ERROR);
    expect(friendlyError("boom")).toBe(GENERIC_ERROR);
  });

  it("passes through a message that is already written for the viewer", () => {
    expect(friendlyError(new FriendlyError("Your account is still starting. Try again in a moment."))).toBe(
      "Your account is still starting. Try again in a moment.",
    );
  });
});
