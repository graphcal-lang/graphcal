import { describe, expect, test } from "vite-plus/test";
import { cellEntries, relatesTo } from "./highlight.ts";
import { viewNode } from "./testModels.ts";

describe("related cells", () => {
  const node = viewNode("a", { axes: ["mode", "component", "life"] });
  const arrangement = { row: 0, col: 1, keys: ["safe", "x", "bol"] };
  const entries = cellEntries(node, arrangement, "safe", "x");

  test("a cell stands at its row, its column and where the other axes are held", () => {
    expect([...entries]).toEqual([
      ["mode", "safe"],
      ["component", "x"],
      ["life", "bol"],
    ]);
    expect(cellEntries(node, arrangement, null, null).size).toBe(0);
  });

  test("a cell of a table held elsewhere on a shared axis does not relate", () => {
    const cell = cellEntries(node, { row: 0, col: 1, keys: ["safe", "x", "eol"] }, "safe", "x");
    expect(relatesTo(entries, node.axes, (axis) => cell.get(axis))).toBe(false);
  });

  test("a cell agreeing on every shared axis relates", () => {
    const cell = new Map([["mode", "safe"]]);
    expect(relatesTo(entries, ["mode"], (axis) => cell.get(axis))).toBe(true);
  });

  test("a cell differing on a shared axis does not", () => {
    const cell = new Map([["mode", "nominal"]]);
    expect(relatesTo(entries, ["mode"], (axis) => cell.get(axis))).toBe(false);
  });

  test("a node sharing no axis has no related cell", () => {
    expect(relatesTo(entries, ["other"], () => "safe")).toBe(false);
  });
});
