import { describe, expect, test } from "vite-plus/test";
import {
  arrangementOf,
  asCol,
  asRow,
  cellKeys,
  defaultArrangement,
  heldOf,
  hold,
  roleOf,
} from "./arrange.ts";

const MODE = ["safe", "obs"];
const CASE = ["near", "far"];
const LIFE = ["bol", "eol"];

describe("the default arrangement", () => {
  test("follows the source: rows, columns, the rest held at their first entry", () => {
    expect(defaultArrangement([MODE, CASE, LIFE])).toEqual({
      row: 0,
      col: 1,
      keys: ["safe", "near", "bol"],
    });
    expect(defaultArrangement([MODE])).toEqual({ row: 0, col: null, keys: ["safe"] });
    expect(defaultArrangement([])).toBeNull();
  });

  test("replaces a stored one that no longer fits the axes", () => {
    const initial = defaultArrangement([MODE, CASE]);
    expect(arrangementOf([MODE, CASE], { row: 2, col: 0, keys: ["safe", "near", "bol"] })).toEqual(
      initial,
    );
    expect(arrangementOf([MODE, CASE], { row: 0, col: 0, keys: ["safe", "near"] })).toEqual(
      initial,
    );
  });

  test("a held entry that is gone falls back to the first", () => {
    expect(
      arrangementOf([MODE, CASE, LIFE], { row: 0, col: 1, keys: ["safe", "near", "gone"] }),
    ).toEqual({ row: 0, col: 1, keys: ["safe", "near", "bol"] });
  });
});

describe("moving an axis", () => {
  const initial = { row: 0, col: 1, keys: ["safe", "near", "bol"] };

  test("a held axis down the rows sends the row axis to be held", () => {
    const next = asRow(initial, 2);
    expect(next).toMatchObject({ row: 2, col: 1 });
    expect(roleOf(next, 0)).toEqual({ kind: "held", key: "safe" });
  });

  test("the column axis down the rows swaps the two", () => {
    expect(asRow(initial, 1)).toMatchObject({ row: 1, col: 0 });
    expect(asCol(initial, 0)).toMatchObject({ row: 1, col: 0 });
  });

  test("a held axis across the columns sends the column axis to be held", () => {
    const next = asCol(initial, 2);
    expect(next).toMatchObject({ row: 0, col: 2 });
    expect(heldOf(next)).toEqual([1]);
  });

  test("holding the column axis leaves a single column", () => {
    expect(hold(initial, 1, "far")).toEqual({ row: 0, col: null, keys: ["safe", "far", "bol"] });
  });

  test("holding the row axis moves the column axis down the rows", () => {
    expect(hold(initial, 0, "obs")).toEqual({ row: 1, col: null, keys: ["obs", "near", "bol"] });
  });

  test("with no column axis, holding the row axis brings the first held axis down", () => {
    const single = { row: 0, col: null, keys: ["safe", "far", "bol"] };
    expect(hold(single, 0, "obs")).toEqual({ row: 1, col: null, keys: ["obs", "far", "bol"] });
    // A held axis goes back across the columns.
    expect(asCol(single, 2)).toEqual({ row: 0, col: 2, keys: ["safe", "far", "bol"] });
  });

  test("holding a held axis only moves it to another entry", () => {
    expect(hold(initial, 2, "eol")).toEqual({ row: 0, col: 1, keys: ["safe", "near", "eol"] });
  });

  test("with two axes, holding one leaves a single column of the other", () => {
    const two = { row: 0, col: 1, keys: ["safe", "near"] };
    expect(hold(two, 0, "obs")).toEqual({ row: 1, col: null, keys: ["obs", "near"] });
    expect(hold(two, 1, "far")).toEqual({ row: 0, col: null, keys: ["safe", "far"] });
    // Back across the columns from there.
    expect(asCol(hold(two, 1, "far"), 1)).toMatchObject({ row: 0, col: 1 });
    expect(asCol({ row: 1, col: null, keys: ["obs", "near"] }, 1)).toMatchObject({
      row: 0,
      col: 1,
    });
  });

  test("a table's only axis stays down the rows", () => {
    const one = { row: 0, col: null, keys: ["safe"] };
    expect(hold(one, 0, "obs")).toBe(one);
    expect(asCol(one, 0)).toBe(one);
  });
});

describe("cellKeys", () => {
  test("gives a key per axis in the source's order, whatever the arrangement", () => {
    expect(cellKeys({ row: 0, col: 1, keys: ["safe", "near", "eol"] }, "obs", "far")).toEqual([
      "obs",
      "far",
      "eol",
    ]);
    expect(cellKeys({ row: 2, col: 0, keys: ["safe", "far", "bol"] }, "eol", "obs")).toEqual([
      "obs",
      "far",
      "eol",
    ]);
    expect(cellKeys({ row: 1, col: null, keys: ["safe", "near"] }, "far", null)).toEqual([
      "safe",
      "far",
    ]);
  });
});
