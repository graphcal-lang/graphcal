import { describe, expect, test } from "vite-plus/test";
import { formatArranged, parseArranged } from "./arrangeQuery.ts";
import { axesOf } from "./layout.ts";
import { viewModel, viewNode } from "./testModels.ts";

const index = (id: string, name: string, keys: string[]) => ({
  id,
  name,
  module: "p.m",
  entries: keys.map((key) => ({ key, display: key })),
});

const model = viewModel(
  [
    viewNode("id:balance", { label: "power balance", axes: ["m", "c", "l"] }),
    viewNode("id:square", { label: "square", axes: ["f", "f"] }),
    viewNode("id:scalar", { label: "scalar" }),
  ],
  {
    indexes: [
      index("m", "Mode", ["Safe", "Obs"]),
      index("c", "Case", ["Near", "Far"]),
      index("l", "Life", ["Bol", "Eol #2"]),
      index("f", "Fin(2)", ["#0", "#1"]),
    ],
  },
);
const axes = axesOf(model);

describe("arrangements in the address", () => {
  test("a table as the source declares it is not written", () => {
    expect(formatArranged(model, axes, new Map())).toBe("");
    const initial = { row: 0, col: 1, keys: ["Safe", "Near", "Bol"] };
    expect(formatArranged(model, axes, new Map([["id:balance", initial]]))).toBe("");
  });

  test("names the table, its row and column axes and where the others are held", () => {
    const arranged = new Map([["id:balance", { row: 2, col: 1, keys: ["Obs", "Near", "Bol"] }]]);
    const query = formatArranged(model, axes, arranged);
    expect(query).toBe("?power%20balance=Life,Case,Mode:Obs");
    expect(parseArranged(query, model, axes)).toEqual(arranged);
  });

  test("an empty column and an entry that needs encoding", () => {
    const arranged = new Map([
      ["id:balance", { row: 0, col: null, keys: ["Safe", "Far", "Eol #2"] }],
    ]);
    const query = formatArranged(model, axes, arranged);
    expect(query).toBe("?power%20balance=Mode,,Case:Far,Life:Eol%20%232");
    expect(parseArranged(query, model, axes)).toEqual(arranged);
  });

  test("an axis carried twice is told apart by its occurrence", () => {
    const arranged = new Map([["id:square", { row: 1, col: 0, keys: ["#0", "#0"] }]]);
    const query = formatArranged(model, axes, arranged);
    expect(query).toBe("?square=Fin(2)~1,Fin(2)~0");
    expect(parseArranged(query, model, axes)).toEqual(arranged);
  });

  test("what names no table, axis or entry is ignored", () => {
    expect(parseArranged("?gone=Life,Case", model, axes).size).toBe(0);
    expect(parseArranged("?scalar=Life,Case", model, axes).size).toBe(0);
    expect(parseArranged("?square=Nope,Fin(2)~0", model, axes).size).toBe(0);
    expect(parseArranged("?square=%E0%A4%A", model, axes).size).toBe(0);
    expect(parseArranged("", model, axes).size).toBe(0);
    // An unknown entry falls back to the axis's first.
    expect(parseArranged("?power%20balance=Life,Case,Mode:Nope", model, axes)).toEqual(
      new Map([["id:balance", { row: 2, col: 1, keys: ["Safe", "Near", "Bol"] }]]),
    );
  });
});
