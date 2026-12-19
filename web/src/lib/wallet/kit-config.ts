import { Address, hash, Keypair, StrKey, xdr } from "@stellar/stellar-sdk";
import { NETWORK_PASSPHRASE } from "../chain/config";

/**
 * The smart-account-kit setup the browser and the server agree on. No secrets: everything here is a
 * public testnet id. Shared by the wallet (lib/wallet) and the relay policy (lib/server/relay-policy),
 * so the relay sponsors exactly the wallets the browser creates.
 *
 * Sources (smart-account-kit v0.11.1):
 *  - account WASM: docs/deployments-stellar-accounts-0.8-2026-10-25.md line 41 (stellar-accounts v0.8.0)
 *    and demo/.env.example line 22;
 *  - WebAuthn verifier: the same deployments doc line 117 ("Testnet wallets keep CC7EKIHQ…") and
 *    demo/.env.example line 29. Its on-chain WASM is e63a030d…, the 1e513890 WebAuthn verifier;
 *  - indexer: dist/indexer.js line 17 (DEFAULT_INDEXER_URLS for the testnet passphrase);
 *  - shared deployer: dist/constants.js line 70 (DEFAULT_DEPLOYER_SEED) and dist/kit.js line 348.
 */

/** stellar-accounts v0.8.0 smart account, the build new wallets use. */
export const ACCOUNT_WASM_HASH = "c514d35ea67eaea9bfc1fb3327854c0c06111bc1ddebd4fe217c504c1004b9e1";

/** The testnet WebAuthn (secp256r1) verifier every passkey signer points at. */
export const WEBAUTHN_VERIFIER_ADDRESS = "CC7EKIHQP3TN4CARQDND6CEOY2UXLWWC2X5GHTD5NLAT7BG5GPZIOM3F";

/** Mercury's public smart-account indexer for testnet (finds a wallet from a passkey on a new device). */
export const INDEXER_URL = "https://testnet.mercurydata.app/rest/smart-account-indexer";

/** Our relay route: the kit POSTs `{ func, auth }` here and Channels pays the fee. */
export const RELAYER_URL = "/api/relay";

/**
 * The kit's shared, sign-only deployer: a keypair derived from a public seed. It salts every wallet's
 * address and signs the deploy authorization, but never pays (the relay does). Its key is public, so it
 * must never be a fee source.
 */
export const SHARED_DEPLOYER = Keypair.fromRawEd25519Seed(hash(new TextEncoder().encode("openzeppelin-smart-account-kit"))).publicKey();

/**
 * The wallet address the kit deploys for a passkey: the shared deployer with salt sha256(credentialId)
 * (smart-account-kit dist/utils.js, deriveContractAddress).
 */
export function deriveWalletAddress(credentialId: Uint8Array, networkPassphrase = NETWORK_PASSPHRASE): string {
  const preimage = xdr.HashIdPreimage.envelopeTypeContractId(
    new xdr.HashIdPreimageContractId({
      networkId: hash(new TextEncoder().encode(networkPassphrase)),
      contractIdPreimage: xdr.ContractIdPreimage.contractIdPreimageFromAddress(
        new xdr.ContractIdPreimageFromAddress({ address: Address.fromString(SHARED_DEPLOYER).toScAddress(), salt: hash(credentialId) }),
      ),
    }),
  );
  return StrKey.encodeContract(hash(preimage.toXdr()));
}

/** base64url (no padding) to bytes, as WebAuthn ids are written. Throws on anything else. */
export function fromBase64Url(text: string): Uint8Array {
  if (!/^[A-Za-z0-9_-]*$/.test(text)) throw new Error("not base64url");
  const b64 = text.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((text.length + 3) % 4);
  return Uint8Array.from(atob(b64), (ch) => ch.charCodeAt(0));
}

export function toBase64Url(bytes: Uint8Array): string {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}
