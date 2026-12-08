// What changed in a file since the base ref, as the code pane marks it on
// the head's text: the changed lines, and in a table only the cells that
// changed. Lines are compared with runs of whitespace as one space, so a
// table whose columns were only re-aligned is not marked. Nothing of the
// base's text is shown: a removed line leaves no mark. Pure.
import type { Range, ViewModel, ViewNode } from "./model.ts";
import { oneLine } from "./values.ts";

export interface SourceMarks {
  /** 0-based lines of the head's text marked whole. */
  lines: number[];
  /** Ranges of the head's text marked alone: the changed cells of tables. */
  ranges: Range[];
}

/** Above this many line pairs the lines are matched by content alone, not in order. */
const ORDERED_LIMIT = 4_000_000;

/**
 * Which of `head`'s lines have no counterpart in `base`: those outside a
 * longest common subsequence of the two, each line paired with the earliest
 * one like it (blank lines never count).
 */
function changedLines(base: readonly string[], head: readonly string[]): Set<number> {
  const changed = new Set<number>();
  let start = 0;
  while (start < base.length && start < head.length && base[start] === head[start]) start += 1;
  // No common suffix is set aside: taken first, it would pair a closing line
  // with the last one like it, and mark the wrong end of an added block.
  const endBase = base.length;
  const endHead = head.length;
  const n = endBase - start;
  const m = endHead - start;
  if (n * m > ORDERED_LIMIT) {
    const known = new Set(base.slice(start, endBase));
    for (let j = start; j < endHead; j += 1) {
      if (!known.has(head[j] as string)) changed.add(j);
    }
  } else {
    const table: Uint32Array[] = [];
    for (let i = 0; i <= n; i += 1) table.push(new Uint32Array(m + 1));
    for (let i = n - 1; i >= 0; i -= 1) {
      const row = table[i] as Uint32Array;
      const next = table[i + 1] as Uint32Array;
      for (let j = m - 1; j >= 0; j -= 1) {
        row[j] =
          base[start + i] === head[start + j]
            ? (next[j + 1] as number) + 1
            : Math.max(next[j] as number, row[j + 1] as number);
      }
    }
    let i = 0;
    let j = 0;
    while (j < m) {
      if (i < n && base[start + i] === head[start + j]) {
        i += 1;
        j += 1;
      } else if (
        i < n &&
        ((table[i + 1] as Uint32Array)[j] as number) >= ((table[i] as Uint32Array)[j + 1] as number)
      ) {
        i += 1;
      } else {
        changed.add(start + j);
        j += 1;
      }
    }
  }
  for (const line of changed) if (head[line] === "") changed.delete(line);
  return changed;
}

/** The text of `range` in `lines`; null when the range is not inside them. */
function textAt(lines: readonly string[], range: Range): string | null {
  const { start, end } = range;
  if (start.line > end.line || end.line >= lines.length) return null;
  if (start.line === end.line) {
    return (lines[start.line] as string).slice(start.character, end.character);
  }
  const parts = [(lines[start.line] as string).slice(start.character)];
  for (let line = start.line + 1; line < end.line; line += 1) parts.push(lines[line] as string);
  parts.push((lines[end.line] as string).slice(0, end.character));
  return parts.join("\n");
}

function inFile(node: ViewNode, file: string): boolean {
  return node.source !== null && node.source.file === file;
}

/** A written cell of a table: its keys and its text on one line. */
interface WrittenCell {
  keys: readonly string[];
  text: string;
}

/** The written cells of the base's nodes in `file`, by node id. */
function baseCells(
  base: ViewModel,
  lines: readonly string[],
  file: string,
): Map<string, WrittenCell[]> {
  const cells = new Map<string, WrittenCell[]>();
  for (const node of base.nodes) {
    if (!inFile(node, file)) continue;
    const written: WrittenCell[] = [];
    for (const cell of node.source?.cells ?? []) {
      const text = textAt(lines, cell.range);
      if (text !== null) written.push({ keys: cell.keys, text: oneLine(text) });
    }
    cells.set(node.id, written);
  }
  return cells;
}

function sameKeys(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((key, i) => key === b[i]);
}

/**
 * The marks for `file`, whose text is `headText` and was `baseText` (null: a
 * new file, marked whole). With both models, a changed table is marked cell
 * by cell: a changed line that holds changed cells marks only those. The
 * models' ranges must be on these texts; without the models only lines are
 * marked.
 */
export function sourceMarks(
  file: string,
  baseText: string | null,
  headText: string,
  base: ViewModel | null,
  head: ViewModel | null,
): SourceMarks {
  const headLines = headText.split("\n");
  if (baseText === null) {
    const all = headLines.flatMap((line, i) => (oneLine(line) === "" ? [] : [i]));
    return { lines: all, ranges: [] };
  }
  const baseLines = baseText.split("\n");
  const changed = changedLines(baseLines.map(oneLine), headLines.map(oneLine));
  const ranges: Range[] = [];
  /** Lines that hold a changed cell: the cell is marked, not the line. */
  const refined = new Set<number>();
  if (base !== null && head !== null) {
    const before = baseCells(base, baseLines, file);
    for (const node of head.nodes) {
      const written = inFile(node, file) ? before.get(node.id) : undefined;
      // A table the base does not have is new: its changed lines say so.
      if (written === undefined) continue;
      for (const cell of node.source?.cells ?? []) {
        const text = textAt(headLines, cell.range);
        if (text === null) continue;
        const was = written.find((old) => sameKeys(old.keys, cell.keys));
        if (was !== undefined && was.text === oneLine(text)) continue;
        ranges.push(cell.range);
        for (let line = cell.range.start.line; line <= cell.range.end.line; line += 1) {
          refined.add(line);
        }
      }
    }
  }
  const lines = [...changed].filter((line) => !refined.has(line)).sort((a, b) => a - b);
  return { lines, ranges };
}
