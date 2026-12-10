// The sheet's values as the code pane shows them: one inlay at the end of
// each declaring line of the shown file. Pure.
import { axisName, entryName, type Axis } from "./layout.ts";
import type { ViewModel } from "./model.ts";
import { displayAt } from "./values.ts";

/** A value shown at the end of a line: the line is 1-based, as the model counts. */
export interface Inlay {
  line: number;
  text: string;
  /** Whether this is the line of the node selected in the sheet. */
  selected: boolean;
}

/**
 * `= 5 W` for a scalar; `[Mode]` for an indexed value, or `[Mode] · Safe = 5 W`
 * for the node whose cell is selected.
 */
export function inlaysOf(
  model: ViewModel,
  axes: ReadonlyMap<string, Axis>,
  /** The selected node and the entry keys of its selected cell, one per axis (none for a head). */
  selection: { id: string; keys: readonly string[] } | null,
): Inlay[] {
  const file = model.module.file;
  const inlays: Inlay[] = [];
  for (const node of model.nodes) {
    if (node.source === null || node.source.file !== file) continue;
    const picked = selection !== null && selection.id === node.id;
    let text: string;
    if (node.axes.length === 0) {
      text = `= ${displayAt(node, [])}`;
    } else {
      const names = `[${node.axes.map((axis) => axisName(axes, axis)).join(", ")}]`;
      const keys = picked ? selection.keys : [];
      const entries = keys.map((key, i) => entryName(axes, node.axes[i] ?? "", key));
      text =
        keys.length > 0 ? `${names} · ${entries.join(", ")} = ${displayAt(node, keys)}` : names;
    }
    inlays.push({ line: node.source.line, text, selected: picked });
  }
  return inlays;
}
