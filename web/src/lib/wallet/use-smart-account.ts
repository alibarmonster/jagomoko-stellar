"use client";

import * as React from "react";
import type { Call } from "../chain/calls";
import { FriendlyError } from "../chain/errors";

/**
 * The viewer's wallet. On Stellar it becomes a passkey smart account (smart-account-kit) whose fees a
 * relayer pays, so a viewer never holds XLM for fees and never sees one. Until that lands, there is no
 * wallet: the status is always "off", and every action asks the viewer to sign in.
 */
export interface ViewerAccount {
  /** the smart account's address (C…): this is the viewer's identity in the game */
  address: string;
  /** submits ONE invocation (see lib/chain/calls) and resolves once it is in a ledger */
  send: (calls: Call[]) => Promise<{ hash: string; blockNumber: bigint }>;
  /** signs a message as the account, for /api/profile */
  signMessage: (message: string) => Promise<string>;
}

export type AccountStatus =
  | { status: "off" }
  | { status: "starting" }
  | { status: "ready"; account: ViewerAccount }
  | { status: "error"; message: string };

const OFF: AccountStatus = { status: "off" };

/** Where a transaction goes out once the wallet exists (signed by the passkey, sent through the relay). */
export async function submit(_calls: Call[]): Promise<{ hash: string; blockNumber: bigint }> {
  throw new FriendlyError("Wallet not connected.");
}

export function useSmartAccount() {
  const state = OFF;

  /** Resolves with the account once it is ready; with no wallet yet, says to sign in. */
  const whenReady = React.useCallback(async (_timeoutMs = 30_000): Promise<ViewerAccount> => {
    throw new FriendlyError("Sign in first.");
  }, []);

  return { state, whenReady };
}
