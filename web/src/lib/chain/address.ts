import { StrKey } from "@stellar/stellar-sdk";

/** An account (G…) or contract (C…) address. Stellar addresses have one spelling: no checksum casing. */
export function isStellarAddress(value: string): boolean {
  return StrKey.isValidEd25519PublicKey(value) || StrKey.isValidContract(value);
}
