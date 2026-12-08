// The reader's arrangements of a sheet's tables as the address carries them,
// after the file:
//
//   #owner/repo@ref/path/to/file.gcl?power_balance=Life,Case,Mode:Safe
//   #owner/repo@ref/path/to/file.gcl?power_balance=Mode,,Case:Far,Life:Bol
//
// One `table=row,column,held:entry,…` per rearranged table, joined with `&`;
// the column is empty when every other axis is held. A table is named by its
// label and an axis by its name, as the source spells them, so an address
// reads like the file and survives a new evaluation; an axis the table carries
// twice gets its occurrence (`Fin(2)~1`). Every part is percent-encoded. A
// table left as the source declares it is not written, and what no longer
// names a table, an axis or an entry is ignored.
import {
  arrangementOf,
  defaultArrangement,
  heldOf,
  sameArrangement,
  type Arrangement,
} from "./arrange.ts";
import { axisName, type Axis } from "./layout.ts";
import type { ViewModel, ViewNode } from "./model.ts";

/** How each axis of a node is written, by position: its name, with its occurrence when the name repeats. */
function axisTokens(node: ViewNode, axes: ReadonlyMap<string, Axis>): string[] {
  const names = node.axes.map((axis) => axisName(axes, axis));
  return names.map((name, i) => {
    if (names.filter((other) => other === name).length === 1) return name;
    return `${name}~${names.slice(0, i).filter((other) => other === name).length}`;
  });
}

function axisKeysOf(node: ViewNode, axes: ReadonlyMap<string, Axis>): string[][] {
  return node.axes.map((axis) => axes.get(axis)?.keys ?? []);
}

/** `?table=…&table=…` for the tables arranged otherwise than the source declares; empty when none is. */
export function formatArranged(
  model: ViewModel,
  axes: ReadonlyMap<string, Axis>,
  arranged: ReadonlyMap<string, Arrangement>,
): string {
  const parts: string[] = [];
  for (const node of model.nodes) {
    const axisKeys = axisKeysOf(node, axes);
    const initial = defaultArrangement(axisKeys);
    const arrangement = arrangementOf(axisKeys, arranged.get(node.id));
    if (initial === null || arrangement === null || sameArrangement(initial, arrangement)) continue;
    const tokens = axisTokens(node, axes).map(encodeURIComponent);
    const held = heldOf(arrangement).map(
      (i) => `${tokens[i] ?? ""}:${encodeURIComponent(arrangement.keys[i] ?? "")}`,
    );
    const col = arrangement.col === null ? "" : (tokens[arrangement.col] ?? "");
    parts.push(
      `${encodeURIComponent(node.label)}=${[tokens[arrangement.row] ?? "", col, ...held].join(",")}`,
    );
  }
  return parts.length === 0 ? "" : `?${parts.join("&")}`;
}

function decode(text: string): string | null {
  try {
    return decodeURIComponent(text);
  } catch {
    return null;
  }
}

function parseTable(
  node: ViewNode,
  axes: ReadonlyMap<string, Axis>,
  text: string,
): Arrangement | null {
  const axisKeys = axisKeysOf(node, axes);
  const initial = defaultArrangement(axisKeys);
  if (initial === null) return null;
  const tokens = axisTokens(node, axes);
  const positionOf = (raw: string): number | null => {
    const position = tokens.indexOf(decode(raw) ?? "");
    return position === -1 ? null : position;
  };
  const [rawRow = "", rawCol = "", ...rawHeld] = text.split(",");
  const row = positionOf(rawRow);
  const col = rawCol === "" ? null : positionOf(rawCol);
  if (row === null || (rawCol !== "" && col === null)) return null;
  const keys = [...initial.keys];
  for (const raw of rawHeld) {
    const at = raw.indexOf(":");
    const position = at === -1 ? null : positionOf(raw.slice(0, at));
    const key = at === -1 ? null : decode(raw.slice(at + 1));
    if (position !== null && key !== null) keys[position] = key;
  }
  return arrangementOf(axisKeys, { row, col, keys });
}

/** The arrangements a query (`?table=…`, as `formatArranged` writes it) names, by node id. */
export function parseArranged(
  query: string,
  model: ViewModel,
  axes: ReadonlyMap<string, Axis>,
): Map<string, Arrangement> {
  const arranged = new Map<string, Arrangement>();
  const text = query.startsWith("?") ? query.slice(1) : query;
  for (const part of text.split("&")) {
    const at = part.indexOf("=");
    if (at === -1) continue;
    const label = decode(part.slice(0, at));
    const node = model.nodes.find((n) => n.label === label);
    const arrangement = node ? parseTable(node, axes, part.slice(at + 1)) : null;
    if (node && arrangement !== null) arranged.set(node.id, arrangement);
  }
  return arranged;
}
