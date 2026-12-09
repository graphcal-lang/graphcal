import { cellKeys, roleOf } from "./arrange.ts";
import { el } from "./dom.ts";
import type { Axis, Band, Column, Layout, Role, Zone } from "./layout.ts";
import { axisName, entryName, ZONES, zoneOf } from "./layout.ts";
import { guessedFileName, isExternal, type NodeKind, type ViewNode } from "./model.ts";
import { rowRuns, type Hidden } from "./rows.ts";
import { setTip } from "./tip.ts";
import {
  displayOf,
  shortMagnitude,
  statusOf,
  tableStatusOf,
  valueAt,
  type Status,
} from "./values.ts";

const MARK: Record<NodeKind, string> = {
  param: "◇",
  const: "○",
  node: "●",
  assert: "✓",
};

/** A value taken from another file: a diamond with a dot inside. */
export const EXTERNAL_MARK = "⟐";

function markOf(node: ViewNode): string {
  return isExternal(node) ? EXTERNAL_MARK : MARK[node.kind];
}

/** The head class: `kind-external` for a value read from another file, else the declaration kind. */
function kindClass(node: ViewNode): string {
  return `kind-${isExternal(node) ? "external" : node.kind}`;
}

export const RULER_WIDTH = 136;

/**
 * Whether `column` shows a sub-header line: in an axis band, when any column
 * of the band has sub-columns (so their rows line up); otherwise its own.
 */
function hasSubRow(column: Column, band: Band): boolean {
  return band.axis !== null ? band.columns.some((c) => c.subs.length > 0) : column.subs.length > 0;
}

/** Whether the band's tables carry a line of axis chips: when any of them has two axes or more. */
function hasChipRow(band: Band): boolean {
  return band.columns.some((c) => c.node.axes.length > 1);
}

/**
 * One chip per axis of a table, in declaration order: `Mode ↓` down the rows,
 * `Case →` across the columns, `Life: Bol` held at an entry. A chip opens the
 * menu that moves its axis between these roles. A table with one axis has
 * nothing to move: its line is empty, so the band's rows stay aligned.
 */
function renderChips(column: Column, axes: ReadonlyMap<string, Axis>): HTMLElement {
  const line = el("div", "col-axes");
  const { node, arrangement } = column;
  if (arrangement === null || node.axes.length < 2) return line;
  node.axes.forEach((axis, position) => {
    const role = roleOf(arrangement, position);
    const chip = el("button", `axis-chip axis-${role.kind}`);
    chip.type = "button";
    chip.dataset.node = node.id;
    chip.dataset.position = String(position);
    const name = axisName(axes, axis);
    if (role.kind === "held") {
      chip.append(
        el("span", "axis-chip-name", `${name}:`),
        el("span", "axis-chip-entry", entryName(axes, axis, role.key)),
      );
    } else {
      chip.append(
        el("span", "axis-chip-name", name),
        el("span", "axis-chip-role", role.kind === "row" ? "↓" : "→"),
      );
    }
    chip.append(el("span", "axis-chip-caret", "▾"));
    line.append(chip);
  });
  return line;
}

/**
 * The two-line head: mark, name and (for an external) its origin on the first
 * line; the type on the second. Folded, the value joins the second line, so the
 * values of a stack of folded boxes line up at their right edge.
 */
/** `TODO` / `BLOCKED` in place of a value; hovering it names the unfinished formulas (see `tip.ts`). */
function statusChip(status: Status): HTMLElement {
  const chip = el("span", `status status-${status.kind}`, status.label);
  setTip(chip, status.note);
  return chip;
}

function renderHead(column: Column, folded = false): HTMLElement {
  const { node } = column;
  const head = el("div", `col-head ${kindClass(node)}`);
  head.dataset.node = node.id;
  // An external names the file it is taken from in small type above its name.
  if (isExternal(node)) head.append(el("div", "col-origin", guessedFileName(node.module)));
  const title = el("div", "col-title");
  title.append(el("span", "mark", markOf(node)), el("span", "name", node.name));
  // The first line of the `///` doc sits after the name, cut short; folded, there is no room.
  const doc = node.doc?.split("\n")[0]?.trim() ?? "";
  if (doc !== "" && !folded) {
    const note = el("span", "col-doc", doc);
    setTip(note, node.doc ?? "");
    title.append(note);
  }
  // A display unit that could not be applied: the value is shown in SI.
  if (node.presentation.length > 0) {
    const warn = el("span", "col-presentation", "⚠");
    setTip(warn, node.presentation.join("\n"));
    title.append(warn);
  }
  // A table has no single value to replace, so its status sits beside its name.
  const status = tableStatusOf(node);
  if (status !== null && column.rows.length > 0) title.append(statusChip(status));
  head.append(title);
  const meta = el("div", "col-meta");
  if (node.dimension !== null) {
    // Folded, the unit travels with the value instead.
    const type = node.unit && !folded ? `${node.dimension} · ${node.unit}` : node.dimension;
    meta.append(el("span", "col-type", type));
  }
  if (folded) {
    const slot = el("span", "head-value");
    slot.append(...valueSpans(column));
    meta.append(slot);
  }
  head.append(meta);
  return head;
}

/** A value as spans: magnitude with its unit set apart, pass / fail for an assert. */
function valueSpans(column: Column): HTMLElement[] {
  const value = column.node.value;
  const status = statusOf(column.node);
  if (status !== null) return [statusChip(status)];
  if (value && value.kind === "quantity" && value.unit) {
    return [
      el("span", "magnitude", shortMagnitude(value.magnitude)),
      el("span", "unit", value.unit),
    ];
  }
  if (value && value.kind === "bool" && column.node.kind === "assert") {
    return [el("span", value.value ? "pass" : "fail", value.display.toLowerCase())];
  }
  return [el("span", "magnitude", displayOf(value))];
}

function cellText(column: Column, keys: readonly string[]): string {
  const value = valueAt(column.node.value, keys);
  if (value && value.kind === "quantity") return shortMagnitude(value.magnitude);
  return displayOf(value);
}

/** The entry keys a gap element hides, as `renderGap` recorded them. */
export function gapKeys(gap: HTMLElement): string[] {
  const raw: unknown = JSON.parse(gap.dataset.keys ?? "[]");
  return Array.isArray(raw) ? raw.filter((key): key is string => typeof key === "string") : [];
}

/** A collapsed run of hidden rows: a thin dotted gap that keeps the rows aligned. */
function renderGap(keys: string[], axis: string, axes: ReadonlyMap<string, Axis>): HTMLElement {
  const gap = el("div", "row-gap");
  gap.dataset.axis = axis;
  // The keys are opaque, so they travel as a JSON array rather than joined.
  gap.dataset.keys = JSON.stringify(keys);
  const names = keys.map((key) => entryName(axes, axis, key));
  setTip(gap, `${keys.length} hidden: ${names.join(", ")} · click to show`, "hint");
  return gap;
}

/** A column of an axis band, or a labelled box in the no-axis band. */
function renderTable(
  column: Column,
  band: Band,
  hidden: Hidden,
  axes: ReadonlyMap<string, Axis>,
): HTMLElement {
  const root = el("div", `col role-${column.role} table`);
  root.dataset.node = column.node.id;
  root.append(renderHead(column));
  if (hasChipRow(band)) root.append(renderChips(column, axes));
  const { arrangement } = column;
  if (hasSubRow(column, band)) {
    const sub = el("div", "col-sub");
    sub.style.gridTemplateColumns = `repeat(${Math.max(1, column.subs.length)}, minmax(0, 1fr))`;
    const subAxis =
      arrangement === null || arrangement.col === null
        ? ""
        : (column.node.axes[arrangement.col] ?? "");
    for (const key of column.subs) {
      sub.append(el("span", "sub-label", entryName(axes, subAxis, key)));
    }
    root.append(sub);
  }
  const body = el("div", "col-body");
  const subCount = Math.max(1, column.subs.length);
  body.style.gridTemplateColumns = `repeat(${subCount}, minmax(0, 1fr))`;
  const rowAxis = band.axis ?? "";
  const status = statusOf(column.node);
  for (const run of rowRuns(column.rows, hidden.get(rowAxis))) {
    if (run.kind === "gap") {
      const gap = renderGap(run.labels, rowAxis, axes);
      gap.style.gridColumn = "1 / -1";
      body.append(gap);
      continue;
    }
    const row = run.label;
    const stripe = run.visible % 2 === 1 ? " stripe" : "";
    const subs = column.subs.length > 0 ? column.subs : [null];
    for (const sub of subs) {
      const keys = arrangement === null ? [] : cellKeys(arrangement, row, sub);
      const cell = el("div", `cell${stripe}`, cellText(column, keys));
      cell.dataset.node = column.node.id;
      const missing = valueAt(column.node.value, keys);
      if (missing?.kind === "unavailable") cell.classList.add("cell-unavailable");
      if (status !== null) setTip(cell, status.note);
      else if (missing?.kind === "unavailable") {
        const table = tableStatusOf(column.node);
        if (table !== null) setTip(cell, table.note);
      }
      cell.dataset.row = row;
      if (sub !== null) cell.dataset.sub = sub;
      body.append(cell);
    }
  }
  root.append(body);
  return root;
}

/** A scalar box: one value, unit set apart. */
function renderBox(column: Column, axes: ReadonlyMap<string, Axis>): HTMLElement {
  const root = el("div", `col role-${column.role} box`);
  root.dataset.node = column.node.id;
  root.append(renderHead(column));
  // A table whose row axis has no entry to list is drawn as a box; its chips
  // stay, so another of its axes can be put down the rows.
  if (column.node.axes.length > 1) root.append(renderChips(column, axes));
  const body = el("div", "box-value");
  body.dataset.node = column.node.id;
  // The whole value area answers a hover, not only the short word in it.
  const status = statusOf(column.node);
  if (status !== null) setTip(body, status.note);
  body.append(...valueSpans(column));
  root.append(body);
  return root;
}

/**
 * A folded column. A scalar box keeps its two-line head with the value on
 * the second line; a table becomes a narrow vertical strip (mark on top,
 * the name written downwards, one tick per visible row), so folding it
 * gives the width back while its rows stay aligned with the band's.
 */
function renderFolded(column: Column, band: Band, hidden: Hidden): HTMLElement {
  const root = el("div", `col role-${column.role} folded`);
  root.dataset.node = column.node.id;
  setTip(root, `${column.node.name} · click to expand`, "hint");
  if (column.rows.length === 0) {
    root.append(renderHead(column, true));
    return root;
  }
  root.classList.add("strip");
  const head = el("div", `col-head fold-head ${kindClass(column.node)}`);
  head.dataset.node = column.node.id;
  head.append(el("span", "mark", markOf(column.node)));
  root.append(head);
  const strip = el("div", "fold-strip");
  strip.append(el("span", "fold-name", column.node.name));
  const ticks = el("div", "fold-ticks");
  if (hasChipRow(band)) ticks.append(el("span", "fold-axes"));
  if (hasSubRow(column, band)) ticks.append(el("span", "fold-sub"));
  for (const run of rowRuns(column.rows, hidden.get(band.axis ?? ""))) {
    if (run.kind === "gap") {
      ticks.append(el("span", "fold-gap"));
      continue;
    }
    const tick = el("span", "fold-tick");
    tick.dataset.node = column.node.id;
    tick.dataset.row = run.label;
    ticks.append(tick);
  }
  strip.append(ticks);
  root.append(strip);
  return root;
}

function renderColumn(
  column: Column,
  band: Band,
  options: RenderOptions,
  axes: ReadonlyMap<string, Axis>,
): HTMLElement {
  const element = options.folded.has(column.node.id)
    ? renderFolded(column, band, options.hidden)
    : column.rows.length === 0
      ? renderBox(column, axes)
      : renderTable(column, band, options.hidden, axes);
  return column.received === null ? element : renderStacked(column.received, element);
}

/**
 * A param on top of the imported value it receives: both declarations are
 * there, the value behind and shifted up and left, so its file shows along
 * its top edge. The param keeps its place, and with it the rows of its band.
 */
function renderStacked(received: ViewNode, front: HTMLElement): HTMLElement {
  const stacked = el("div", "stacked");
  const back = el("div", "col back");
  back.dataset.node = received.id;
  const head = el("div", "col-head kind-external");
  head.dataset.node = received.id;
  head.append(el("div", "col-origin", guessedFileName(received.module)));
  const title = el("div", "col-title");
  title.append(el("span", "mark", EXTERNAL_MARK), el("span", "name", received.name));
  head.append(title);
  back.append(head);
  setTip(back, `${received.label}: the value this param receives`, "hint");
  stacked.append(back, front);
  return stacked;
}

/**
 * The ruler reserves its width at the left of the band; its labels are placed
 * right against the band's first table (see placeRulers), not at the far left.
 */
function renderRuler(band: Band, hidden: Hidden, axes: ReadonlyMap<string, Axis>): HTMLElement {
  const ruler = el("div", "ruler");
  ruler.style.width = `${RULER_WIDTH}px`;
  if (band.axis === null) return ruler;
  const inner = el("div", "ruler-inner");
  inner.style.width = `${RULER_WIDTH}px`;
  const hiddenCount = hidden.get(band.axis)?.size ?? 0;
  const box = el("div", "ruler-box");
  box.dataset.axis = band.axis;
  const note = el(
    "div",
    "ruler-note",
    hiddenCount > 0
      ? `${band.labels.length - hiddenCount} / ${band.labels.length}`
      : String(band.labels.length),
  );
  const origin = axes.get(band.axis)?.origin ?? null;
  if (origin !== null) {
    // Where the axis is declared, in small type above its name as on an external's head.
    box.classList.add("imported");
    box.append(el("div", "ruler-origin", guessedFileName(origin)));
  }
  box.append(el("div", "ruler-axis", axisName(axes, band.axis)), note);
  inner.append(box);
  if (hasChipRow(band)) inner.append(el("div", "ruler-axes"));
  if (band.columns.some((c) => c.subs.length > 0)) inner.append(el("div", "ruler-sub"));
  for (const run of rowRuns(band.labels, hidden.get(band.axis))) {
    if (run.kind === "gap") {
      const gap = renderGap(run.labels, band.axis, axes);
      gap.classList.add("ruler-gap");
      gap.textContent = `⋯ ${run.labels.length} hidden`;
      inner.append(gap);
      continue;
    }
    const row = el(
      "div",
      `row-label${run.visible % 2 === 1 ? " stripe" : ""}`,
      entryName(axes, band.axis, run.label),
    );
    row.dataset.row = run.label;
    row.dataset.axis = band.axis;
    inner.append(row);
  }
  ruler.append(inner);
  return ruler;
}

/** Move each axis band's labels to sit right against the band's first table. */
function placeRulers(container: HTMLElement): void {
  const origin = container.getBoundingClientRect();
  const k = container.offsetWidth > 0 ? origin.width / container.offsetWidth : 1;
  for (const band of container.querySelectorAll<HTMLElement>(".band-axis")) {
    const inner = band.querySelector<HTMLElement>(".ruler-inner");
    if (!inner) continue;
    const bandLeft = band.getBoundingClientRect().left;
    const lefts = [...band.querySelectorAll<HTMLElement>(".col")].map(
      (c) => (c.getBoundingClientRect().left - bandLeft) / k,
    );
    const first = lefts.length > 0 ? Math.min(...lefts) : RULER_WIDTH;
    inner.style.left = `${Math.max(0, first - RULER_WIDTH)}px`;
  }
}

export interface RenderOptions {
  folded: ReadonlySet<string>;
  hidden: Hidden;
}

function renderBand(
  band: Band,
  options: RenderOptions,
  axes: ReadonlyMap<string, Axis>,
): HTMLElement {
  const section = el("section", `band ${band.axis === null ? "band-scalar" : "band-axis"}`);
  section.dataset.band = String(band.index);
  section.append(renderRuler(band, options.hidden, axes));
  const zones = el("div", "zones");
  for (const zone of ZONES) {
    const columns = band.columns.filter((c) => zoneOf(c.role) === zone);
    const zoneEl = el("div", `zone zone-${zone}`);
    zoneEl.dataset.zone = zone;
    // Each element is a column or, in the no-axis band, a stack of columns;
    // its role is that of its top box.
    const items: { role: Role; element: HTMLElement }[] = [];
    if (band.axis === null) {
      // Boxes are packed into stacks; a stack is one position in the band.
      const stacks = new Map<number, Column[]>();
      for (const column of columns) {
        stacks.set(column.position, [...(stacks.get(column.position) ?? []), column]);
      }
      for (const [, stack] of [...stacks].sort(([a], [b]) => a - b)) {
        const stackEl = el("div", "stack");
        const ordered = stack.sort((a, b) => a.tierRow - b.tierRow);
        for (const column of ordered) {
          stackEl.append(renderColumn(column, band, options, axes));
        }
        items.push({ role: ordered[0].role, element: stackEl });
      }
    } else {
      for (const column of columns) {
        items.push({
          role: column.role,
          element: renderColumn(column, band, options, axes),
        });
      }
    }
    if (zone === "node") {
      // Outputs are the aligned right end of the node zone, so one halo can
      // enclose them across every band without covering other node columns.
      for (const group of ["node", "output"] as const) {
        const groupEl = el("div", `group group-${group}`);
        groupEl.dataset.group = group;
        for (const item of items) {
          if ((item.role === "output") === (group === "output")) groupEl.append(item.element);
        }
        zoneEl.append(groupEl);
      }
    } else {
      for (const item of items) zoneEl.append(item.element);
    }
    zones.append(zoneEl);
  }
  section.append(zones);
  return section;
}

function renderZoneHead(): HTMLElement {
  const head = el("div", "zone-head");
  head.append(el("div", "ruler-spacer"));
  const zones = el("div", "zones");
  const labels: Record<Zone, string> = {
    const: "const",
    param: "param · inputs",
    node: "node · derived",
  };
  for (const zone of ZONES) {
    const zoneEl = el("div", `zone zone-${zone}`);
    zoneEl.dataset.zone = zone;
    zoneEl.append(el("span", `zone-label label-${zone}`, labels[zone]));
    zones.append(zoneEl);
  }
  head.append(zones);
  return head;
}

/**
 * One faint halo behind all output boxes. The output groups are aligned across
 * bands, so the halo spans bands without covering other node columns. Call it
 * after the wires are drawn: channel heights move the lower bands.
 */
export function placeHalo(container: HTMLElement): void {
  for (const halo of container.querySelectorAll(".outputs-halo")) halo.remove();
  const outputs = [...container.querySelectorAll<HTMLElement>(".group-output .col")];
  if (outputs.length === 0) return;
  const origin = container.getBoundingClientRect();
  const k = container.offsetWidth > 0 ? origin.width / container.offsetWidth : 1;
  const rects = outputs.map((o) => o.getBoundingClientRect());
  const pad = 6;
  const left = (Math.min(...rects.map((r) => r.left)) - origin.left) / k - pad;
  const top = (Math.min(...rects.map((r) => r.top)) - origin.top) / k - pad;
  const right = (Math.max(...rects.map((r) => r.right)) - origin.left) / k + pad;
  const bottom = (Math.max(...rects.map((r) => r.bottom)) - origin.top) / k + pad;
  const halo = el("div", "outputs-halo");
  halo.style.left = `${left}px`;
  halo.style.top = `${top}px`;
  halo.style.width = `${right - left}px`;
  halo.style.height = `${bottom - top}px`;
  setTip(halo, "outputs: nodes nothing in this file reads, pub nodes, and asserts", "hint");
  halo.append(el("span", "halo-label", "outputs"));
  container.prepend(halo);
}

export function renderView(container: HTMLElement, layout: Layout, options: RenderOptions): void {
  container.replaceChildren();
  container.append(renderZoneHead());
  layout.bands.forEach((band, i) => {
    const channel = el("div", "channel");
    channel.dataset.channel = String(i);
    container.append(channel, renderBand(band, options, layout.axes));
  });
  const last = el("div", "channel");
  last.dataset.channel = String(layout.bands.length);
  container.append(last);
  alignZones(container);
  placeRulers(container);
}

/** Give each zone (and the node / output groups) the same width in every band. */
function alignZones(container: HTMLElement): void {
  const align = (selector: string): void => {
    const parts = [...container.querySelectorAll<HTMLElement>(selector)];
    for (const part of parts) part.style.minWidth = "";
    const width = Math.max(...parts.map((p) => p.getBoundingClientRect().width));
    for (const part of parts) part.style.minWidth = `${Math.ceil(width)}px`;
  };
  for (const group of ["node", "output"]) align(`.group[data-group="${group}"]`);
  for (const zone of ZONES) align(`.zone[data-zone="${zone}"]`);
}
