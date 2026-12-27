import { describe, expect, it } from "vitest";
import { toRow, toStored } from "../src/store.js";

describe("Envio rows ↔ SubQuery entity data", () => {
  it("renames relations and sends null for empty optional fields", () => {
    const row = {
      id: "1-5",
      backer_id: undefined,
      quest_id: "3",
      backerAddress: "GABC",
      amount: 10n,
      claimed: false,
      refund: 0n,
    };
    const stored = toStored("Backing", row as never);
    expect(stored).toMatchObject({ id: "1-5", questId: "3", backerId: null, amount: 10n });
    expect(stored).not.toHaveProperty("quest_id");
  });

  it("rejects fields the schema does not have", () => {
    expect(() => toStored("Protocol", { id: "x", nope: 1 } as never)).toThrow(/no field nope/);
  });

  it("normalises what the store hands back", () => {
    const row = toRow("Protocol", { id: "protocol", creators: "2", players: 16, totalVolume: "123", totalTreasury: null, quests: 3, battles: 1 });
    expect(row).toEqual({ id: "protocol", creators: 2, players: 16, totalVolume: 123n, totalTreasury: undefined, quests: 3, battles: 1 });
  });
});
