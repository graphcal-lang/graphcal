// What a sheet lights: the selected node and its trace (columns, related
// cells, wires), the changes since the base ref, and the rows picked in a
// ruler. The matching of related cells is pure; the rest puts classes on the
// rendered sheet.
import { cellKeys, type Arrangement } from "./arrange.ts";
import { markChangedWires } from "./compareMarks.ts";
import type { ModelDiff } from "./compare.ts";
import type { ViewNode } from "./model.ts";
import type { Sheet } from "./sheet.ts";
import { trace } from "./selection.ts";

/**
 * The entry keys per axis of a cell of `node`: its row, its column and where
 * the table's other axes are held. An axis the table carries twice (a square
 * matrix) has a key per occurrence. Empty for a head or a scalar.
 */
export function cellEntries(
  node: ViewNode | undefined,
  arrangement: Arrangement | null,
  row: string | null,
  sub: string | null,
): Map<string, Set<string>> {
  const entries = new Map<string, Set<string>>();
  if (!node || arrangement === null || row === null) return entries;
  cellKeys(arrangement, row, sub).forEach((key, i) => {
    const axis = node.axes[i];
    // A column axis without a picked column says nothing about it.
    if (axis === undefined || (i === arrangement.col && sub === null)) return;
    const keys = entries.get(axis) ?? new Set<string>();
    keys.add(key);
    entries.set(axis, keys);
  });
  return entries;
}

/**
 * Whether a cell of a related node (its entry key per axis) relates to the
 * selected cell: it agrees on every axis the two nodes share, and they share
 * one (a sum over Component still shares Mode). On an axis either carries
 * twice, nothing says which occurrence answers which, so agreeing on any one
 * is enough: an entry of a vector relates to its row and its column of a
 * square matrix.
 */
export function relatesTo(
  selected: ReadonlyMap<string, ReadonlySet<string>>,
  axes: readonly string[],
  cell: (axis: string) => ReadonlySet<string> | undefined,
): boolean {
  const shared = axes.filter((axis) => selected.has(axis));
  return (
    shared.length > 0 &&
    shared.every((axis) => {
      const own = cell(axis);
      return own !== undefined && [...(selected.get(axis) ?? [])].some((key) => own.has(key));
    })
  );
}

function clearHighlights(s: Sheet): void {
  for (const n of s.viewEl.querySelectorAll<HTMLElement>(
    ".sel, .rel-direct, .rel-all, .row-sel, .rel-cell",
  )) {
    n.classList.remove("sel", "rel-direct", "rel-all", "row-sel", "rel-cell");
  }
  for (const w of s.wiresEl.querySelectorAll<SVGElement>(".wire, .wire-dot")) {
    w.classList.remove("lit", "direct");
    if (w.classList.contains("wire")) w.setAttribute("marker-end", "url(#arrow)");
  }
}

/** Light the sheet's selection and its trace; `diff` lights the changed wires under it. */
export function applySelection(s: Sheet, diff: ModelDiff | null): void {
  clearHighlights(s);
  if (diff) markChangedWires(s.wiresEl, diff);
  const { selection, model, layout, viewEl, wiresEl } = s;
  if (!selection) return;

  const result = trace(selection, model, layout);
  const entries = cellEntries(
    model.nodes.find((n) => n.id === selection.id),
    layout.columns.get(selection.id)?.arrangement ?? null,
    selection.row,
    selection.sub,
  );
  const mark = (id: string, cls: string): void => {
    const column = layout.columns.get(id);
    const col = viewEl.querySelector<HTMLElement>(`.col[data-node="${id}"]`);
    if (!col || !column) return;
    col.classList.add(cls);
    if (id === selection.id) return;
    for (const cell of col.querySelectorAll<HTMLElement>(".cell")) {
      const own = cellEntries(
        column.node,
        column.arrangement,
        cell.dataset.row ?? null,
        cell.dataset.sub ?? null,
      );
      if (relatesTo(entries, column.node.axes, (axis) => own.get(axis))) {
        cell.classList.add("rel-cell");
      }
    }
  };
  mark(selection.id, "sel");
  for (const id of result.all) mark(id, result.direct.has(id) ? "rel-direct" : "rel-all");
  if (selection.row !== null) {
    const band = viewEl.querySelector(
      `.band[data-band="${layout.columns.get(selection.id)?.bandIndex}"]`,
    );
    band?.querySelector(`.row-label[data-row="${selection.row}"]`)?.classList.add("row-sel");
    if (selection.sub !== null) {
      viewEl
        .querySelector(
          `.cell[data-node="${selection.id}"][data-row="${selection.row}"][data-sub="${selection.sub}"]`,
        )
        ?.classList.add("sel");
    } else {
      viewEl
        .querySelector(`.cell[data-node="${selection.id}"][data-row="${selection.row}"]`)
        ?.classList.add("sel");
    }
  }
  for (const w of wiresEl.querySelectorAll<SVGElement>(".wire, .wire-dot")) {
    const { from, to } = w.dataset;
    if (from === undefined || to === undefined) continue;
    const direct = result.edges.get(from, to);
    if (direct === undefined) continue;
    w.classList.remove("diff");
    w.classList.add("lit");
    if (direct) w.classList.add("direct");
    if (w.classList.contains("wire")) w.setAttribute("marker-end", "url(#arrow-lit)");
  }
}

function bandElementOf(s: Sheet, axis: string): HTMLElement | null {
  const index = s.layout.bands.find((b) => b.axis === axis)?.index;
  return index === undefined ? null : s.viewEl.querySelector(`.band[data-band="${index}"]`);
}

/** Picked row labels: the label and the whole row across the band, like a sheet. */
export function applyPicked(s: Sheet): void {
  for (const n of s.viewEl.querySelectorAll<HTMLElement>(".picked, .row-picked")) {
    n.classList.remove("picked", "row-picked");
  }
  const picked = s.picked;
  if (!picked) return;
  for (const label of picked.labels) {
    for (const n of s.viewEl.querySelectorAll<HTMLElement>(`.row-label[data-row="${label}"]`)) {
      if (n.dataset.axis === picked.axis) n.classList.add("picked");
    }
    const band = bandElementOf(s, picked.axis);
    for (const cell of band?.querySelectorAll<HTMLElement>(`.cell[data-row="${label}"]`) ?? []) {
      cell.classList.add("row-picked");
    }
  }
}
