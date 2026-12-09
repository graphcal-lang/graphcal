import { EdgeMap } from "./edges.ts";
import type { Layout } from "./layout.ts";
import type { ViewModel, ViewNode } from "./model.ts";

export type TraceMode = "deps" | "uses";

export interface Selection {
  id: string;
  /** Row label when a cell was selected; null for a header or scalar box. */
  row: string | null;
  sub: string | null;
  mode: TraceMode;
}

export interface Trace {
  /** Nodes one step away. */
  direct: Set<string>;
  /** Every node reachable, including the direct ones. */
  all: Set<string>;
  /** Edges on the traced paths, with direct edges flagged. */
  edges: EdgeMap<boolean>;
}

/** What a trace reads of a sheet. */
export interface TraceSheet {
  model: ViewModel;
  layout: Layout;
}

/** A value read across sheets: `to` shows `from`'s node `fromId` as its external `toId`. */
export interface Hop<S> {
  from: S;
  fromId: string;
  to: S;
  toId: string;
}

export interface CrossTrace<S, L> {
  /** The trace within each sheet it reaches; the selection's own sheet is always there. */
  sheets: Map<S, Trace>;
  /** The hops on the traced paths, flagged when they carry a direct neighbour. */
  hops: Map<L, boolean>;
}

/**
 * The trace of a selection on `sheet`, followed through `links` into the other
 * open sheets. An external and the node that produces it are the same value,
 * so a hop is not a step: what the producer reads is as far from the selection
 * as what the external reads.
 */
export function traceAcross<S extends TraceSheet, L extends Hop<S>>(
  selection: Selection,
  sheet: S,
  links: readonly L[],
): CrossTrace<S, L> {
  const deps = selection.mode === "deps";
  const nodes = new Map<S, Map<string, ViewNode>>();
  const nodesOf = (s: S): Map<string, ViewNode> => {
    let byId = nodes.get(s);
    if (!byId) nodes.set(s, (byId = new Map(s.model.nodes.map((n) => [n.id, n]))));
    return byId;
  };
  const next = (s: S, id: string): string[] =>
    deps
      ? // A value drawn behind its param is on the sheet too, without a column.
        (nodesOf(s).get(id)?.deps ?? []).filter(
          (d) => s.layout.columns.has(d) || s.layout.standIns.has(d),
        )
      : (s.layout.users.get(id) ?? []);
  const sheets = new Map<S, Trace>();
  const traceOf = (s: S): Trace => {
    let found = sheets.get(s);
    if (!found) {
      sheets.set(s, (found = { direct: new Set(), all: new Set(), edges: new EdgeMap() }));
    }
    return found;
  };
  const seen = new Map<S, Set<string>>();
  const visit = (s: S, id: string): boolean => {
    const ids = seen.get(s) ?? new Set<string>();
    seen.set(s, ids);
    if (ids.has(id)) return false;
    ids.add(id);
    return true;
  };
  const hops = new Map<L, boolean>();
  traceOf(sheet);
  visit(sheet, selection.id);
  // Hops go to the front of the queue, so a node is first met at its fewest steps.
  const queue = [{ sheet, id: selection.id, steps: 0 }];
  while (queue.length > 0) {
    const current = queue.shift() as { sheet: S; id: string; steps: number };
    for (const link of links) {
      const [near, nearId, far, farId] = deps
        ? [link.to, link.toId, link.from, link.fromId]
        : [link.from, link.fromId, link.to, link.toId];
      if (near !== current.sheet || nearId !== current.id) continue;
      const direct = current.steps <= 1;
      hops.set(link, direct);
      const found = traceOf(far);
      found.all.add(farId);
      if (direct) found.direct.add(farId);
      if (visit(far, farId)) queue.unshift({ sheet: far, id: farId, steps: current.steps });
    }
    const found = traceOf(current.sheet);
    for (const neighbour of next(current.sheet, current.id)) {
      const first = current.steps === 0;
      if (deps) found.edges.set(neighbour, current.id, first);
      else found.edges.set(current.id, neighbour, first);
      found.all.add(neighbour);
      if (first) found.direct.add(neighbour);
      if (visit(current.sheet, neighbour)) {
        queue.push({ sheet: current.sheet, id: neighbour, steps: current.steps + 1 });
      }
    }
  }
  return { sheets, hops };
}

export function trace(selection: Selection, model: ViewModel, layout: Layout): Trace {
  const sheet = { model, layout };
  return traceAcross(selection, sheet, []).sheets.get(sheet) as Trace;
}
