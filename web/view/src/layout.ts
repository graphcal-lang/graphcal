import { arrangementOf, type Arrangement } from "./arrange.ts";
import { isExternal, type ViewModel, type ViewNode } from "./model.ts";

// Layout grammar: x = role (const → param → node, with outputs as the right
// sub-zone of node), y = shape. A table sits in the band of the axis it has
// down its rows (see arrange.ts); the no-axis band holds the scalars.

export type Role = "const" | "param" | "node" | "output";
export const ROLES: readonly Role[] = ["const", "param", "node", "output"];

/** Outputs are the right end of the node zone, so zones are three. */
export type Zone = "const" | "param" | "node";
export const ZONES: readonly Zone[] = ["const", "param", "node"];
export function zoneOf(role: Role): Zone {
  return role === "output" ? "node" : role;
}

export interface Column {
  node: ViewNode;
  /**
   * The value of another file this param receives (see `receivedBy`): it is
   * drawn behind this column, and has no column of its own.
   */
  received: ViewNode | null;
  role: Role;
  depth: number;
  bandIndex: number;
  /** Index among the band's columns in render order (for no-axis boxes: the stack). */
  position: number;
  /** Row within the stack; 0 for the top box and for every axis-band column. */
  tierRow: number;
  /** How the node's axes are laid out; null for a scalar. */
  arrangement: Arrangement | null;
  /** Entry keys of the rows this column renders: the band's. */
  rows: string[];
  /** Entry keys of the sub-columns (the axis across the columns), if any. */
  subs: string[];
  /** May be folded by fit mode on its own: an intermediate node (never an output). */
  foldable: boolean;
  /** How much the node matters to the rest of the file; low activity folds first. */
  activity: number;
}

/** An index axis as the sheet draws it. */
export interface Axis {
  id: string;
  /** The axis as source spells it. */
  name: string;
  /** The module that declares the axis when it is not this one (an import). */
  origin: string | null;
  /** Entry keys in declaration order. */
  keys: string[];
  /** What a reader sees for each entry key. */
  display: Map<string, string>;
}

/** What a reader sees for an entry of `axis`: its display, or the key when the axis is unknown. */
export function entryName(axes: ReadonlyMap<string, Axis>, axis: string, key: string): string {
  return axes.get(axis)?.display.get(key) ?? key;
}

/** What a reader sees for an axis: its name, or the id when the axis is unknown. */
export function axisName(axes: ReadonlyMap<string, Axis>, axis: string): string {
  return axes.get(axis)?.name ?? axis;
}

export function axesOf(model: ViewModel): Map<string, Axis> {
  return new Map(
    model.indexes.map((index) => [
      index.id,
      {
        id: index.id,
        name: index.name,
        origin: index.module === null || index.module === model.module.id ? null : index.module,
        keys: index.entries.map((entry) => entry.key),
        display: new Map(index.entries.map((entry) => [entry.key, entry.display])),
      },
    ]),
  );
}

export interface Band {
  index: number;
  /** Unrolled axis id, or null for the no-axis band. */
  axis: string | null;
  /** Entry keys of the axis's rows. */
  labels: string[];
  columns: Column[];
}

export interface Layout {
  bands: Band[];
  /** The column of each node placed; a received node (`standIns`) has none. */
  columns: Map<string, Column>;
  /** For each node drawn behind a param instead of placed, that param. */
  standIns: Map<string, string>;
  /** Direct consumers of each node id within the module. */
  users: Map<string, string[]>;
  /** Every axis of the model, by id. */
  axes: Map<string, Axis>;
}

function roleOf(node: ViewNode, hasUsers: boolean): Role {
  // A value read from another file is an input of this one, unless it is a
  // constant there: a constant is one wherever it is read.
  if (isExternal(node)) return node.kind === "const" ? "const" : "param";
  switch (node.kind) {
    case "const":
      return "const";
    case "param":
      return "param";
    case "assert":
      return "output";
    case "node":
      return node.pub || !hasUsers ? "output" : "node";
  }
}

function computeDepths(model: ViewModel): Map<string, number> {
  const byId = new Map(model.nodes.map((n) => [n.id, n]));
  const depths = new Map<string, number>();
  const visiting = new Set<string>();
  const visit = (id: string): number => {
    const known = depths.get(id);
    if (known !== undefined) return known;
    // A recurrence group (internals/recurrence-groups.md) is a cycle between
    // declarations; the back edge counts as depth 0, so the member visited
    // first sits one column right of the others.
    if (visiting.has(id)) return 0;
    visiting.add(id);
    const node = byId.get(id);
    let depth = 0;
    if (node) {
      for (const dep of node.deps) {
        if (byId.has(dep)) depth = Math.max(depth, visit(dep) + 1);
      }
    }
    visiting.delete(id);
    depths.set(id, depth);
    return depth;
  };
  for (const node of model.nodes) visit(node.id);
  return depths;
}

/** The reader's arrangement of each table they rearranged, by node id. */
export type Arranged = ReadonlyMap<string, Arrangement>;

/** Direct consumers of each node id within the module. */
function usersOf(model: ViewModel): Map<string, string[]> {
  const users = new Map<string, string[]>();
  for (const node of model.nodes) {
    for (const dep of node.deps) {
      const list = users.get(dep) ?? [];
      list.push(node.id);
      users.set(dep, list);
    }
  }
  return users;
}

/**
 * The imported values a param only gives a local name to, by the param's id.
 *
 * `param margin: Dimensionless = @n::margin;` and the imported `n::margin`
 * would be two boxes with the same value side by side. When nothing else
 * reads the imported value, the two are stacked: the param in its place,
 * the value behind it. A value some formula also reads directly keeps a
 * place of its own, where its wires can leave it; so does one the reader
 * spread out (`spread`, by the value's id).
 */
export function receivedBy(
  model: ViewModel,
  spread: ReadonlySet<string> = new Set(),
): Map<string, ViewNode> {
  const byId = new Map(model.nodes.map((n) => [n.id, n]));
  const users = usersOf(model);
  const received = new Map<string, ViewNode>();
  for (const node of model.nodes) {
    if (node.kind !== "param" || isExternal(node)) continue;
    const source = byId.get(node.receives ?? "");
    if (source === undefined || source.origin.kind !== "imported") continue;
    if (spread.has(source.id)) continue;
    if ((users.get(source.id) ?? []).length !== 1) continue;
    received.set(node.id, source);
  }
  return received;
}

export function computeLayout(
  model: ViewModel,
  spread: ReadonlySet<string> = new Set(),
  arranged: Arranged = new Map(),
): Layout {
  const users = usersOf(model);
  const received = receivedBy(model, spread);
  const standIns = new Map([...received].map(([param, source]) => [source.id, param]));
  const depths = computeDepths(model);
  const axes = axesOf(model);
  const labelsOf = (axis: string): string[] => axes.get(axis)?.keys ?? [];
  const order = new Map(model.nodes.map((n, i) => [n.id, i]));

  const arrangements = new Map(
    model.nodes.map((node) => [
      node.id,
      arrangementOf(node.axes.map(labelsOf), arranged.get(node.id)),
    ]),
  );
  // Every table goes into the band of the axis down its rows; the no-axis
  // band holds scalars only.
  const bandAxisOf = (node: ViewNode): string | null => {
    const arrangement = arrangements.get(node.id) ?? null;
    return arrangement === null ? null : (node.axes[arrangement.row] ?? null);
  };

  const grouped = new Map<string | null, ViewNode[]>();
  for (const node of model.nodes) {
    if (standIns.has(node.id)) continue;
    const axis = bandAxisOf(node);
    grouped.set(axis, [...(grouped.get(axis) ?? []), node]);
  }
  const axisOrder = new Map(model.indexes.map((i, k) => [i.id, k]));
  const bandAxes = [...grouped.keys()].sort((a, b) => {
    if (a === null) return -1;
    if (b === null) return 1;
    return (axisOrder.get(a) ?? 0) - (axisOrder.get(b) ?? 0);
  });

  const roleRank = new Map(ROLES.map((r, i) => [r, i]));
  const bands: Band[] = [];
  const columns = new Map<string, Column>();
  bandAxes.forEach((axis, bandIndex) => {
    const nodes = [...(grouped.get(axis) ?? [])];
    const band: Band = {
      index: bandIndex,
      axis,
      labels: axis ? labelsOf(axis) : [],
      columns: [],
    };
    const roleOfNode = (node: ViewNode): Role =>
      roleOf(node, (users.get(node.id) ?? []).length > 0);
    nodes.sort((a, b) => {
      const byRole = (roleRank.get(roleOfNode(a)) ?? 0) - (roleRank.get(roleOfNode(b)) ?? 0);
      if (byRole !== 0) return byRole;
      const byDepth = (depths.get(a.id) ?? 0) - (depths.get(b.id) ?? 0);
      if (byDepth !== 0) return byDepth;
      return (order.get(a.id) ?? 0) - (order.get(b.id) ?? 0);
    });
    nodes.forEach((node, position) => {
      const arrangement = arrangements.get(node.id) ?? null;
      const subAxis =
        arrangement === null || arrangement.col === null ? undefined : node.axes[arrangement.col];
      const consumers = users.get(node.id) ?? [];
      const column: Column = {
        node,
        received: received.get(node.id) ?? null,
        role: roleOfNode(node),
        depth: depths.get(node.id) ?? 0,
        bandIndex,
        position,
        tierRow: 0,
        arrangement,
        rows: band.labels,
        subs: subAxis === undefined ? [] : labelsOf(subAxis),
        foldable: node.kind === "node" && !isExternal(node) && roleOfNode(node) === "node",
        // Consumers first, then how far the value travels (depth from params).
        activity: consumers.length * 10 + (depths.get(node.id) ?? 0),
      };
      band.columns.push(column);
      columns.set(node.id, column);
    });
    bands.push(band);
  });
  return { bands, columns, standIns, users, axes };
}

export const BOX_GAP = 10;
export const STACK_GAP = 8;

export interface BoxSize {
  width: number;
  height: number;
}

export interface PackedZone {
  stacks: Column[][];
  width: number;
}

/**
 * Shelf packing of one zone's boxes: keep their order, fill stacks top to
 * bottom up to a height cap, and raise the cap until the stacks fit the zone
 * width. A tall box ends up beside a stack of short ones. Output boxes never
 * share a stack with other node boxes, so the outputs halo stays honest.
 */
export function packZone(
  boxes: Column[],
  size: (id: string) => BoxSize,
  width: number,
  folded: ReadonlySet<string>,
): PackedZone {
  if (boxes.length === 0) return { stacks: [], width: 0 };
  const tallest = Math.max(...boxes.map((b) => size(b.node.id).height));
  let cap = tallest;
  for (;;) {
    const stacks: Column[][] = [];
    const heights: number[] = [];
    const widths: number[] = [];
    const groups: boolean[] = [];
    for (const box of boxes) {
      const { width: w, height: h } = size(box.node.id);
      const isOutput = box.role === "output";
      const isFolded = folded.has(box.node.id);
      let i = heights.findIndex(
        (used, k) => (isFolded || groups[k] === isOutput) && used + STACK_GAP + h <= cap,
      );
      if (i === -1) {
        i = stacks.length;
        stacks.push([]);
        heights.push(-STACK_GAP);
        widths.push(0);
        groups.push(isOutput);
      }
      stacks[i].push(box);
      heights[i] += STACK_GAP + h;
      widths[i] = Math.max(widths[i], w);
    }
    const total = widths.reduce((sum, w) => sum + w, 0) + (stacks.length - 1) * BOX_GAP;
    if (total <= width || cap > tallest * 4) {
      return { stacks, width: total };
    }
    cap += 8;
  }
}

/** Re-create the no-axis band with its boxes packed into stacks per zone. */
export function packScalarBand(
  layout: Layout,
  size: (id: string) => BoxSize,
  zoneWidth: Record<Zone, number>,
  folded: ReadonlySet<string>,
): { layout: Layout; used: Record<Zone, number>; stacked: Record<Zone, boolean> } {
  const used = { const: 0, param: 0, node: 0 };
  const stacked = { const: false, param: false, node: false };
  const scalar = layout.bands.find((b) => b.axis === null);
  if (!scalar) return { layout, used, stacked };
  const columns = new Map(layout.columns);
  const packedColumns: Column[] = [];
  let position = 0;
  for (const zone of ZONES) {
    // Node zone order: full node boxes, then outputs, then folded boxes, which
    // slip into whatever stack has room (typically under the outputs).
    const rank = (c: Column): number => (c.role === "output" ? 1 : folded.has(c.node.id) ? 2 : 0);
    const boxes = scalar.columns
      .filter((c) => zoneOf(c.role) === zone)
      .map((c, i) => ({ c, i }))
      .sort((a, b) => rank(a.c) - rank(b.c) || a.i - b.i)
      .map(({ c }) => c);
    const packed = packZone(boxes, size, zoneWidth[zone], folded);
    used[zone] = packed.width;
    stacked[zone] = packed.stacks.some((s) => s.length > 1);
    for (const stack of packed.stacks) {
      stack.forEach((column, tierRow) => {
        const placed: Column = { ...column, position, tierRow };
        packedColumns.push(placed);
        columns.set(placed.node.id, placed);
      });
      position++;
    }
  }
  const bands = layout.bands.map((b) => (b === scalar ? { ...b, columns: packedColumns } : b));
  return { layout: { ...layout, bands, columns }, used, stacked };
}

/**
 * Barycenter ordering: within each zone, sort columns by the mean x of the
 * columns they are wired to, so wires run short and cross less. Roles stay in
 * their zones; ties keep the depth / declaration order.
 */
export function orderByBarycenter(layout: Layout, model: ViewModel): Layout {
  const roleRank = new Map(ROLES.map((r, i) => [r, i]));
  const neighbours = new Map<string, string[]>();
  for (const node of model.nodes) {
    const list = [...node.deps, ...(layout.users.get(node.id) ?? [])].filter((id) =>
      layout.columns.has(id),
    );
    neighbours.set(node.id, list);
  }
  const x = new Map<string, number>();
  const assign = (bands: Band[]): void => {
    for (const band of bands) {
      for (const role of ROLES) {
        const zone = band.columns.filter((c) => c.role === role);
        zone.forEach((c, i) =>
          x.set(c.node.id, (roleRank.get(role) ?? 0) * 1000 + ((i + 0.5) / zone.length) * 1000),
        );
      }
    }
  };
  let bands = layout.bands;
  assign(bands);
  for (let round = 0; round < 3; round++) {
    bands = bands.map((band) => {
      const ordered = [...band.columns].sort((a, b) => {
        const byRole = (roleRank.get(a.role) ?? 0) - (roleRank.get(b.role) ?? 0);
        if (byRole !== 0) return byRole;
        const key = (c: Column): number => {
          const others = (neighbours.get(c.node.id) ?? []).map((id) => x.get(id) ?? 0);
          return others.length === 0
            ? (x.get(c.node.id) ?? 0)
            : others.reduce((s, v) => s + v, 0) / others.length;
        };
        const byKey = key(a) - key(b);
        if (byKey !== 0) return byKey;
        return a.position - b.position;
      });
      return { ...band, columns: ordered.map((c, position) => ({ ...c, position })) };
    });
    assign(bands);
  }
  const columns = new Map<string, Column>();
  for (const band of bands) for (const c of band.columns) columns.set(c.node.id, c);
  return { ...layout, bands, columns };
}
