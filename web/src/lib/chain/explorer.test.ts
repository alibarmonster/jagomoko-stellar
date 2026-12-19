import { describe, expect, it } from "vitest";
import { EXPLORER, explorerAddress, explorerTx } from "./config";
import { viewTx } from "./explorer";

const CONTRACT = "CDW5MWWFQCJ22QLCSHRYL4QDEAFEMOOKEPYO6BMYHS33BDIYIOJFBQ3Z";
const ACCOUNT = "GB4Z3TD5HGHVVSVHOYUIBBLAW2I56657A74PLZSOZ5ZTE24BZQCYF6EV";
const HASH = "4242fad2925e98a602333fd45c2bf595478d20093afe6f905c2d2cc63f3b4253";

describe("explorer links", () => {
  it("stellar_expert_urls", () => {
    expect(EXPLORER).toEqual({ name: "StellarExpert", url: "https://stellar.expert/explorer/testnet" });
    expect(explorerTx(HASH)).toBe(`https://stellar.expert/explorer/testnet/tx/${HASH}`);
    expect(explorerAddress(CONTRACT)).toBe(`https://stellar.expert/explorer/testnet/contract/${CONTRACT}`);
    expect(explorerAddress(ACCOUNT)).toBe(`https://stellar.expert/explorer/testnet/account/${ACCOUNT}`);
  });

  it("only offer a toast link when there was a transaction", () => {
    expect(viewTx(undefined)).toBeUndefined();
    expect(viewTx(HASH)).toEqual({ label: "View on StellarExpert", href: `https://stellar.expert/explorer/testnet/tx/${HASH}`, web3Only: true });
  });
});
