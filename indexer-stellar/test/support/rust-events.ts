// Reads the `#[contractevent]` structs out of the Soroban sources, so tests can check the decoder's
// event table against what the contracts really emit.
import { readFileSync } from "node:fs";

export type RustEvent = {
  readonly struct: string;
  /** the first topic, as soroban-sdk 30.1.0 derives it (heck 0.5 `to_snake_case` of the struct name) */
  readonly symbol: string;
  readonly topics: readonly string[];
  readonly data: readonly string[];
  /** the `data_format` attribute (default "map") */
  readonly dataFormat: string;
};

/** Every `#[contractevent]` struct in the file, fields in declaration order. */
export function parseContractEvents(path: string): RustEvent[] {
  const src = readFileSync(path, "utf8");
  const out: RustEvent[] = [];
  const re = /#\[contractevent(?:\(([^)]*)\))?\]\s*(?:#\[[^\]]*\]\s*)*pub struct (\w+)\s*\{([^}]*)\}/g;
  for (const m of src.matchAll(re)) {
    const [, args = "", struct = "", body = ""] = m;
    if (/\btopics\s*=/.test(args)) throw new Error(`${struct}: custom prefix topics are not supported`);
    const topics: string[] = [];
    const data: string[] = [];
    let topic = false;
    for (const raw of body.split("\n")) {
      const line = raw.trim();
      if (line === "#[topic]") topic = true;
      const field = /^pub (\w+):/.exec(line);
      if (field) {
        (topic ? topics : data).push(field[1]!);
        topic = false;
      }
    }
    out.push({ struct, symbol: toSnakeCase(struct), topics, data, dataFormat: /data_format\s*=\s*"([^"]+)"/.exec(args)?.[1] ?? "map" });
  }
  return out;
}

const isLower = (c: string) => c !== c.toUpperCase() && c === c.toLowerCase();
const isUpper = (c: string) => c !== c.toLowerCase() && c === c.toUpperCase();

/** Port of heck 0.5.0 `ToSnakeCase` (the crate soroban-sdk-macros uses for event names). */
export function toSnakeCase(s: string): string {
  const words: string[] = [];
  for (const word of s.split(/[^\p{L}\p{N}]/u)) {
    const chars = [...word];
    let init = 0;
    type Mode = "boundary" | "lower" | "upper";
    let mode: Mode = "boundary";
    for (let i = 0; i < chars.length; i++) {
      const c = chars[i]!;
      const next = chars[i + 1];
      if (next === undefined) {
        words.push(chars.slice(init).join(""));
        break;
      }
      const nextMode: Mode = isLower(c) ? "lower" : isUpper(c) ? "upper" : mode;
      if (nextMode === "lower" && isUpper(next)) {
        words.push(chars.slice(init, i + 1).join(""));
        init = i + 1;
        mode = "boundary";
      } else if (mode === "upper" && isUpper(c) && isLower(next)) {
        words.push(chars.slice(init, i).join(""));
        init = i;
        mode = "boundary";
      } else {
        mode = nextMode;
      }
    }
  }
  return words.map((w) => w.toLowerCase()).join("_");
}
