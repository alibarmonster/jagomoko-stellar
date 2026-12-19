import { describe, expect, it } from "vitest";
import { formatXlm, parseXlm, STROOPS_PER_XLM } from "./xlm";

describe("parseXlm", () => {
  it("parses whole and fractional XLM into stroops exactly, with no float math", () => {
    expect(parseXlm("12.5")).toBe(125_000_000n);
    expect(parseXlm("1")).toBe(STROOPS_PER_XLM);
    expect(parseXlm("0.0000001")).toBe(1n);
    expect(parseXlm(".5")).toBe(5_000_000n);
    expect(parseXlm("5.")).toBe(50_000_000n);
    expect(parseXlm(" 1,000.25 ")).toBe(10_002_500_000n);
    // 0.1 + 0.2 style float error would show up here
    expect(parseXlm("0.3")).toBe(3_000_000n);
    expect(parseXlm("123456789.1234567")).toBe(1_234_567_891_234_567n);
  });

  it("refuses more than 7 decimals, signs, exponents, junk and zero", () => {
    for (const bad of ["", ".", "0", "0.0000000", "1.00000001", "-1", "+1", "1e3", "abc", "1.2.3", "$5", "NaN", "Infinity", "0x10"]) {
      expect(parseXlm(bad), bad).toBeNull();
    }
  });

  it("refuses absurdly long numbers instead of building a huge bigint", () => {
    expect(parseXlm("1".repeat(13))).toBeNull();
    expect(parseXlm("1".repeat(12))).toBe(BigInt("1".repeat(12)) * STROOPS_PER_XLM);
  });
});

describe("formatXlm", () => {
  it("shows stroops as XLM with trailing zeros trimmed", () => {
    expect(formatXlm(125_000_000n)).toBe("12.5");
    expect(formatXlm(10_000_000n)).toBe("1");
    expect(formatXlm(1n)).toBe("0.0000001");
    expect(formatXlm(0n)).toBe("0");
    expect(formatXlm(12_345_670_000_000n)).toBe("1,234,567");
    expect(formatXlm(-5_000_000n)).toBe("−0.5");
  });

  it("round-trips with parseXlm", () => {
    for (const s of ["12.5", "0.0000001", "1,234.5678901", "99"]) expect(formatXlm(parseXlm(s)!)).toBe(s);
  });
});
