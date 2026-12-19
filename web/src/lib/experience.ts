import { load, save } from "./utils/persist";

/**
 * How much of the blockchain the screens show. Everything runs on Stellar either way; only the
 * receipts differ.
 *   web2 (the default): it feels like any app. A tip is just "sent"; no transaction links,
 *         account addresses, contracts, chains or token names.
 *   web3: the receipts are on screen. Explorer links, the account's address, and the contracts
 *         behind the treasury and the pool.
 * The choice lives in this browser (localStorage).
 */
export type Experience = "web2" | "web3";

export const EXPERIENCES: readonly Experience[] = ["web2", "web3"];
export const DEFAULT_EXPERIENCE: Experience = "web2";
const STORAGE_KEY = "jagomoko.experience";

export const isExperience = (value: unknown): value is Experience => value === "web2" || value === "web3";

let current: Experience | null = null;
const listeners = new Set<() => void>();

/** The experience this browser chose (the default until it chooses). */
export function getExperience(): Experience {
  if (current === null) {
    const saved = typeof window === "undefined" ? null : load<string>(STORAGE_KEY);
    current = isExperience(saved) ? saved : DEFAULT_EXPERIENCE;
  }
  return current;
}

export function setExperience(next: Experience): void {
  if (next === getExperience()) return;
  current = next;
  save(STORAGE_KEY, next);
  for (const listener of listeners) listener();
}

/** Calls `listener` whenever the experience changes, here or in another tab. */
export function subscribeExperience(listener: () => void): () => void {
  listeners.add(listener);
  const onStorage = (e: StorageEvent) => {
    if (e.key !== STORAGE_KEY) return;
    current = null; // re-read what the other tab saved
    listener();
  };
  if (typeof window !== "undefined") window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(listener);
    if (typeof window !== "undefined") window.removeEventListener("storage", onStorage);
  };
}
