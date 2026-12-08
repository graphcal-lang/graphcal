// How a table's axes are laid on the sheet: one axis down the rows, at most
// one across the columns, and every other axis held at one of its entries, so
// a table of any rank is drawn as a two-dimensional slice. The reader moves
// the axes between these roles with the chips in the table's head. Pure.
//
// Axes are named by their position in the node's `axes`: a table may carry the
// same axis twice (a square matrix), so an axis id does not name one of them.

export interface Arrangement {
  /** Position of the axis down the rows; the table sits in that axis's band. */
  row: number;
  /** Position of the axis across the columns; null when every other axis is held. */
  col: number | null;
  /**
   * An entry key per axis, by position: where a held axis stands. For the row
   * and column axes it is where they would stand if they were held next.
   */
  keys: readonly string[];
}

/** What an axis does in an arrangement. */
export type AxisRole = { kind: "row" } | { kind: "col" } | { kind: "held"; key: string };

/** The entry keys of each axis of a node, by position, in declaration order. */
export type AxisKeys = readonly (readonly string[])[];

/**
 * The arrangement a table starts from, in the order the source declares its
 * axes: the first down the rows, the second across the columns, the others
 * held at their first entry. Null for a scalar.
 */
export function defaultArrangement(axisKeys: AxisKeys): Arrangement | null {
  if (axisKeys.length === 0) return null;
  return {
    row: 0,
    col: axisKeys.length > 1 ? 1 : null,
    keys: axisKeys.map((keys) => keys[0] ?? ""),
  };
}

/** `stored` when it still fits the node's axes (a model may have changed under it), else the default. */
export function arrangementOf(
  axisKeys: AxisKeys,
  stored: Arrangement | undefined,
): Arrangement | null {
  const fallback = defaultArrangement(axisKeys);
  if (fallback === null || stored === undefined) return fallback;
  const inRange = (position: number): boolean =>
    Number.isInteger(position) && position >= 0 && position < axisKeys.length;
  const fits =
    inRange(stored.row) &&
    (stored.col === null || (inRange(stored.col) && stored.col !== stored.row)) &&
    stored.keys.length === axisKeys.length;
  if (!fits) return fallback;
  // An entry that is gone falls back to the axis's first.
  const keys = stored.keys.map((key, i) =>
    axisKeys[i]?.includes(key) ? key : (fallback.keys[i] ?? ""),
  );
  return { row: stored.row, col: stored.col, keys };
}

export function sameArrangement(a: Arrangement, b: Arrangement): boolean {
  return a.row === b.row && a.col === b.col && heldOf(a).every((i) => a.keys[i] === b.keys[i]);
}

export function roleOf(arrangement: Arrangement, position: number): AxisRole {
  if (position === arrangement.row) return { kind: "row" };
  if (position === arrangement.col) return { kind: "col" };
  return { kind: "held", key: arrangement.keys[position] ?? "" };
}

/** Positions of the held axes, in declaration order. */
export function heldOf(arrangement: Arrangement): number[] {
  return arrangement.keys
    .map((_, i) => i)
    .filter((i) => i !== arrangement.row && i !== arrangement.col);
}

/** Put the axis at `position` down the rows; the axis that was there takes its role. */
export function asRow(arrangement: Arrangement, position: number): Arrangement {
  if (position === arrangement.row) return arrangement;
  return {
    ...arrangement,
    row: position,
    col: position === arrangement.col ? arrangement.row : arrangement.col,
  };
}

/**
 * Put the axis at `position` across the columns; the axis that was there takes
 * its role. Taken from the rows with no column axis to swap in, the first
 * held axis moves down the rows.
 */
export function asCol(arrangement: Arrangement, position: number): Arrangement {
  if (position === arrangement.col) return arrangement;
  if (position !== arrangement.row) return { ...arrangement, col: position };
  const row = arrangement.col ?? heldOf(arrangement)[0];
  // A table with one axis keeps it down the rows.
  return row === undefined ? arrangement : { ...arrangement, row, col: position };
}

/**
 * Hold the axis at `position` at `key`: the table shows one axis fewer. Taken
 * from the columns, it leaves the table a single column. Taken from the rows,
 * the column axis moves down the rows, or the first held axis when there is no
 * column axis. A table's only axis stays down the rows.
 */
export function hold(arrangement: Arrangement, position: number, key: string): Arrangement {
  const keys = arrangement.keys.map((k, i) => (i === position ? key : k));
  if (position === arrangement.col) return { ...arrangement, col: null, keys };
  if (position !== arrangement.row) return { ...arrangement, keys };
  const row = arrangement.col ?? heldOf(arrangement)[0];
  return row === undefined ? arrangement : { row, col: null, keys };
}

/**
 * The entry key per axis of the cell at `row` (and `sub`, when there is a
 * column axis), outermost axis first: what a value lookup or a source cell is
 * addressed by.
 */
export function cellKeys(arrangement: Arrangement, row: string, sub: string | null): string[] {
  return arrangement.keys.map((key, i) =>
    i === arrangement.row ? row : i === arrangement.col && sub !== null ? sub : key,
  );
}
