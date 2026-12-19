/**
 * Where the sign-in / create-character flow is, from the session alone, so closing and reopening a
 * popup resumes it. "loading" is the moment after the passkey, while the account starts: without
 * it the screen would flash back to the passkey step.
 */
export type AuthStep = "passkey" | "loading" | "role" | "gold" | "done";

export function authStep(s: {
  ready: boolean;
  signedIn: boolean;
  hasCharacter: boolean;
  /** practice gold is in (or was just claimed) */
  hasGold: boolean;
}): AuthStep {
  if (!s.signedIn) return "passkey";
  if (!s.ready) return "loading";
  if (!s.hasCharacter) return "role";
  return s.hasGold ? "done" : "gold";
}

/** "Step n of 4" in the create-character flow. */
export const AUTH_STEP_NUMBER: Record<AuthStep, 1 | 2 | 3 | 4> = { passkey: 1, loading: 2, role: 3, gold: 4, done: 4 };
