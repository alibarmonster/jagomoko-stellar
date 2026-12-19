import { describe, expect, it } from "vitest";
import { DEFAULT_INDEXER_URLS, SmartAccountKit } from "smart-account-kit";
// not in the package's export map: read straight from the installed file to cross-check the derivation
import { deriveContractAddress } from "../../../node_modules/smart-account-kit/dist/utils.js";
import { NETWORK_PASSPHRASE, RPC_URL } from "../chain/config";
import { ACCOUNT_WASM_HASH, deriveWalletAddress, fromBase64Url, INDEXER_URL, SHARED_DEPLOYER, toBase64Url, WEBAUTHN_VERIFIER_ADDRESS } from "./kit-config";

describe("kit-config agrees with smart-account-kit 0.11.1", () => {
  const kit = new SmartAccountKit({
    rpcUrl: RPC_URL,
    networkPassphrase: NETWORK_PASSPHRASE,
    accountWasmHash: ACCOUNT_WASM_HASH,
    webauthnVerifierAddress: WEBAUTHN_VERIFIER_ADDRESS,
    rpId: "localhost",
    allowedOrigins: ["http://localhost:3000"],
    indexerUrl: false,
    externalSignerStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
  });

  it("uses the kit's shared deployer", () => {
    expect(SHARED_DEPLOYER).toBe(kit.deployerPublicKey);
  });

  it("uses the kit's default testnet indexer", () => {
    expect(INDEXER_URL).toBe(DEFAULT_INDEXER_URLS[NETWORK_PASSPHRASE]);
  });

  it("derives the wallet address from the credential id like the kit", () => {
    const credentialId = new TextEncoder().encode("jagomoko-test-credential");
    const address = deriveWalletAddress(credentialId);
    expect(address).toMatch(/^C[A-Z2-7]{55}$/);
    expect(address).toBe(deriveContractAddress(credentialId, SHARED_DEPLOYER, NETWORK_PASSPHRASE));
    expect(deriveWalletAddress(new TextEncoder().encode("another"))).not.toBe(address);
    expect(deriveWalletAddress(credentialId, "Public Global Stellar Network ; September 2015")).not.toBe(address);
  });

  it("round-trips base64url", () => {
    const bytes = Uint8Array.from({ length: 70 }, (_, i) => (i * 37) % 256);
    expect(fromBase64Url(toBase64Url(bytes))).toEqual(bytes);
    expect(() => fromBase64Url("a+b/")).toThrow();
  });
});
