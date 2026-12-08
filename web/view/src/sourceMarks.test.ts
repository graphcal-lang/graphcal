import { describe, expect, test } from "vite-plus/test";
import type { Cell, ViewModel, ViewNode } from "./model.ts";
import { sourceMarks } from "./sourceMarks.ts";

const FILE = "src/m.gcl";

/** A table node of `FILE` whose written cells are found in `text` by their text, one per line. */
function table(id: string, text: string, cells: [key: string, cell: string][]): ViewNode {
  const lines = text.split("\n");
  const written: Cell[] = cells.map(([key, cell]) => {
    const line = lines.findIndex((l) => l.includes(`${key}:`));
    const character = (lines[line] ?? "").indexOf(cell);
    return {
      keys: [key],
      range: { start: { line, character }, end: { line, character: character + cell.length } },
    };
  });
  return {
    id,
    name: id,
    label: id,
    module: "p.m",
    kind: "const",
    origin: { kind: "local" },
    element: "quantity",
    axes: ["C"],
    dimension: "Mass",
    unit: "g",
    pub: true,
    deps: [],
    expr: null,
    source: { file: FILE, line: 1, expr_range: null, cells: written },
    value: null,
    presentation: [],
  };
}

function model(nodes: ViewNode[]): ViewModel {
  return {
    version: 1,
    module: { name: "p.m", file: FILE },
    target: { kind: "module" },
    indexes: [],
    nodes,
    asserts: [],
  } as unknown as ViewModel;
}

describe("sourceMarks", () => {
  test("a changed line is marked; a removed one leaves no mark", () => {
    const base = "a = 1;\ngone = 0;\nb = 2;\n// agreed: no\n";
    const head = "a = 1;\nb = 3;\n// agreed: yes\nc = 4;\n";
    expect(sourceMarks(FILE, base, head, null, null)).toEqual({ lines: [1, 2, 3], ranges: [] });
  });

  test("whitespace alone is no change", () => {
    const base = "t = table {\n    A: 1 g;\n    Bb: 22 g;\n};\n";
    const head = "t = table {\n    A:     1 g;\n    Bb:   22 g;\n};\n\n";
    expect(sourceMarks(FILE, base, head, null, null)).toEqual({ lines: [], ranges: [] });
  });

  test("a new file is marked whole, blank lines aside", () => {
    expect(sourceMarks(FILE, null, "a = 1;\n\nb = 2;\n", null, null)).toEqual({
      lines: [0, 2],
      ranges: [],
    });
  });

  test("in a table the changed cells are marked within their lines, through re-aligned columns", () => {
    const base = "t = table {\n    A: 1 g;\n    Bb: 9999 g;\n};\n";
    const head = "t = table {\n    A:            1 g;\n    Bb:  todo<Mass> {};\n};\n";
    const marks = sourceMarks(
      FILE,
      base,
      head,
      model([
        table("t", base, [
          ["A", "1 g"],
          ["Bb", "9999 g"],
        ]),
      ]),
      model([
        table("t", head, [
          ["A", "1 g"],
          ["Bb", "todo<Mass> {}"],
        ]),
      ]),
    );
    expect(marks).toEqual({
      lines: [2],
      ranges: [{ start: { line: 2, character: 9 }, end: { line: 2, character: 22 } }],
    });
  });

  test("a row whose cell is the same but whose comment changed is marked whole", () => {
    const base = "t = table {\n    A: 1 g; // guess\n};\n";
    const head = "t = table {\n    A: 1 g; // measured\n};\n";
    const cells: [string, string][] = [["A", "1 g"]];
    const marks = sourceMarks(
      FILE,
      base,
      head,
      model([table("t", base, cells)]),
      model([table("t", head, cells)]),
    );
    expect(marks).toEqual({ lines: [1], ranges: [] });
  });

  test("a new row and a new table are marked by their lines", () => {
    const base = "t = table {\n    A: 1 g;\n};\n";
    const head = "t = table {\n    A: 1 g;\n    B: 2 g;\n};\nu = table {\n    A: 5 g;\n};\n";
    const marks = sourceMarks(
      FILE,
      base,
      head,
      model([table("t", base, [["A", "1 g"]])]),
      model([
        table("t", head, [
          ["A", "1 g"],
          ["B", "2 g"],
        ]),
        table("u", head.split("\n").slice(4).join("\n"), []),
      ]),
    );
    expect(marks.ranges).toEqual([
      { start: { line: 2, character: 7 }, end: { line: 2, character: 10 } },
    ]);
    expect(marks.lines).toEqual([2, 4, 5, 6]);
  });

  test("a file too long to order still marks a line written once more than at the base", () => {
    const many = Array.from({ length: 2100 }, (_, i) => `// line ${i}`);
    const base = ["// A", "// B", ...many].join("\n");
    const head = ["// B", "// A", "// B", ...many].join("\n");
    expect(sourceMarks("m.gcl", base, head, null, null).lines).toEqual([2]);
  });
});
