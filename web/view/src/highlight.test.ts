import { describe, expect, test } from "vite-plus/test";
import { cellEntries, relatesTo, sharedEntries } from "./highlight.ts";
import { viewNode } from "./testModels.ts";

describe("related cells", () => {
  const node = viewNode("a", { axes: ["mode", "component", "life"] });
  const arrangement = { row: 0, col: 1, keys: ["safe", "x", "bol"] };
  const entries = cellEntries(node, arrangement, "safe", "x");

  test("a cell stands at its row, its column and where the other axes are held", () => {
    expect([...entries]).toEqual([
      ["mode", new Set(["safe"])],
      ["component", new Set(["x"])],
      ["life", new Set(["bol"])],
    ]);
    expect(cellEntries(node, arrangement, null, null).size).toBe(0);
  });

  test("a cell of a table held elsewhere on a shared axis does not relate", () => {
    const cell = cellEntries(node, { row: 0, col: 1, keys: ["safe", "x", "eol"] }, "safe", "x");
    expect(relatesTo(entries, node.axes, (axis) => cell.get(axis))).toBe(false);
  });

  test("a cell agreeing on every shared axis relates", () => {
    const cell = new Map([["mode", new Set(["safe"])]]);
    expect(relatesTo(entries, ["mode"], (axis) => cell.get(axis))).toBe(true);
  });

  test("a cell differing on a shared axis does not", () => {
    const cell = new Map([["mode", new Set(["nominal"])]]);
    expect(relatesTo(entries, ["mode"], (axis) => cell.get(axis))).toBe(false);
  });

  test("a node sharing no axis has no related cell", () => {
    expect(relatesTo(entries, ["other"], () => new Set(["safe"]))).toBe(false);
  });

  test("an entry of a vector relates to its row and its column of a square matrix", () => {
    const vector = cellEntries(
      viewNode("v", { axes: ["f"] }),
      { row: 0, col: null, keys: ["#0"] },
      "#0",
      null,
    );
    const matrix = viewNode("m", { axes: ["f", "f"] });
    const at = (row: string, sub: string) =>
      cellEntries(matrix, { row: 0, col: 1, keys: ["#0", "#0"] }, row, sub);
    expect([...at("#0", "#1")]).toEqual([["f", new Set(["#0", "#1"])]]);
    const relates = (row: string, sub: string) =>
      relatesTo(vector, matrix.axes, (axis) => at(row, sub).get(axis));
    expect(relates("#0", "#1")).toBe(true);
    expect(relates("#1", "#0")).toBe(true);
    expect(relates("#1", "#1")).toBe(false);
  });
});

describe("entries shared across sheets", () => {
  // An include binds the library's `I` to the root's: the port on the root
  // sheet has the library's id, its producer on the instance's sheet the root's.
  const entries = new Map([["lib/I", new Set(["a"])]]);

  test("the producer's axis takes the port's selected entry", () => {
    const shared = sharedEntries(entries, [[["root/I"], ["lib/I"]]]);
    expect([...shared]).toEqual([
      ["lib/I", new Set(["a"])],
      ["root/I", new Set(["a"])],
    ]);
    expect(relatesTo(shared, ["root/I"], () => new Set(["a"]))).toBe(true);
    expect(relatesTo(shared, ["root/I"], () => new Set(["b"]))).toBe(false);
  });

  test("axes pair up in order, and through a chain of sheets", () => {
    const shared = sharedEntries(new Map([["x", "a"]]), [
      [
        ["z", "p"],
        ["y", "q"],
      ],
      [["y"], ["x"]],
    ]);
    expect(shared.get("z")).toBe("a");
    expect(shared.has("p")).toBe(false);
  });

  test("axes with the same id on both sheets change nothing", () => {
    expect([...sharedEntries(entries, [[["lib/I"], ["lib/I"]]])]).toEqual([...entries]);
  });
});
