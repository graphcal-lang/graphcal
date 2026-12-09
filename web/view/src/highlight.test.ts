import { describe, expect, test } from "vite-plus/test";
import { relatesTo, selectedEntries, sharedEntries } from "./highlight.ts";
import { viewNode } from "./testModels.ts";

describe("related cells", () => {
  const entries = selectedEntries(
    { id: "a", row: "safe", sub: "x", mode: "deps" },
    viewNode("a", { axes: ["mode", "component"] }),
  );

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

describe("entries shared across sheets", () => {
  // An include binds the library's `I` to the root's: the port on the root
  // sheet has the library's id, its producer on the instance's sheet the root's.
  const entries = new Map([["lib/I", "a"]]);

  test("the producer's axis takes the port's selected entry", () => {
    const shared = sharedEntries(entries, [[["root/I"], ["lib/I"]]]);
    expect([...shared]).toEqual([
      ["lib/I", "a"],
      ["root/I", "a"],
    ]);
    expect(relatesTo(shared, ["root/I"], () => "a")).toBe(true);
    expect(relatesTo(shared, ["root/I"], () => "b")).toBe(false);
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
