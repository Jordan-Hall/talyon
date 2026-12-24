import { describe, expect, it } from "vitest";
import { readTable } from "./pineTable";

describe("a script's table", () => {
  it("fills the gaps, keeps its corner and stays readable on its own colour", () => {
    const t = readTable({ position: "position.bottom_left", cells: [{ row: 0, col: 0, text: "Trend", bg_color: "#FFFF00" }, { row: 1, col: 1, text: "Up", bg_color: "#000080" }] })!;
    expect([t.down, t.across]).toEqual(["bottom", "left"]);
    expect(t.rows.map((r) => r.map((c) => c.text))).toEqual([["Trend", ""], ["", "Up"]]);
    expect(t.rows[0]![0]!.ink).toBe("#000000");
    expect(t.rows[1]![1]!.ink).toBe("#ffffff");
  });
  it("draws nothing for an empty table or cells far out of range", () => {
    expect(readTable({ position: "top_right", cells: [] })).toBeNull();
    expect(readTable({ position: "top_right", cells: [{ row: 1e9, col: 0, text: "x" }] })).toBeNull();
  });
});
