import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { COMMON_ERRORS, CONTRACT_ERRORS, ERROR_SOURCES } from "./spec";

/**
 * The error tables are copied from the Soroban sources, so they cannot drift: each one must equal the
 * `#[contracterror]` enum of its crate (codes and names, in order).
 */
const SOURCES = new URL("../../../../contracts-stellar/contracts/", import.meta.url);

/** `Name = code` pairs of every `#[contracterror]` enum in a file, outside its test module. */
function contractErrors(file: string): Record<number, string> {
  const text = readFileSync(new URL(file, SOURCES), "utf8").split(/#\[cfg\(test\)\]\s*mod tests?\s*\{/)[0]!;
  const out: Record<number, string> = {};
  for (const block of text.matchAll(/#\[contracterror\][\s\S]*?enum \w+ \{([\s\S]*?)\}/g)) {
    for (const [, name, code] of block[1]!.matchAll(/^\s*(\w+)\s*=\s*(\d+),?/gm)) out[Number(code)] = name!;
  }
  return out;
}

describe("contract error tables", () => {
  it("match the Rust #[contracterror] enums of every crate", () => {
    for (const [key, files] of Object.entries(ERROR_SOURCES)) {
      const fromRust = Object.assign({}, ...files.map(contractErrors));
      expect(CONTRACT_ERRORS[key as keyof typeof CONTRACT_ERRORS], key).toEqual(fromRust);
    }
  });

  it("match the shared common errors", () => {
    expect(COMMON_ERRORS).toEqual(contractErrors("common/src/lib.rs"));
  });

  it("cover the codes the indexer and the screens rely on", () => {
    expect(CONTRACT_ERRORS.vault[14]).toBe("PriceStale");
    expect(CONTRACT_ERRORS.quests[4]).toBe("ChallengeWindowOpen");
    expect(CONTRACT_ERRORS.practiceFaucet[10]).toBe("Cooldown");
  });
});
