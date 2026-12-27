// The SubQuery sandbox (a vm2 NodeVM) has no structuredClone, which BufferedTx uses to copy rows.
// Rows only hold primitives, bigints, arrays and plain objects, so a plain deep copy is enough.
function clone<T>(value: T): T {
  if (Array.isArray(value)) return value.map(clone) as T;
  if (value !== null && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value)) out[k] = clone(v);
    return out as T;
  }
  return value;
}

const g = globalThis as { structuredClone?: <T>(value: T) => T };
if (typeof g.structuredClone !== "function") g.structuredClone = clone;

export {};
