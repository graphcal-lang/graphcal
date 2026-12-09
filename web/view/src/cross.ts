// Wires between sheets. A value read from another pane leaves that pane at the
// right end of its box's head, runs down the gutter between the pane columns,
// enters the consumer's channel (below its own lanes) and rises into the port
// box.
import { SVG_NS } from "./dom.ts";
import type { Layout } from "./layout.ts";
import { isExternal, type ViewModel, type ViewNode } from "./model.ts";
import { readTarget, sameTarget, type ViewTarget } from "./target.ts";
import {
  anchorsOf,
  LANE_GAP,
  laneYOf,
  marker,
  roundedPath,
  scalarTierCount,
  scaleOf,
  type Anchors,
  type Port,
} from "./wires.ts";

export interface CrossSheet {
  key: ViewTarget;
  model: ViewModel;
  layout: Layout;
  viewEl: HTMLElement;
  paneEl: HTMLElement;
}

export interface CrossLink {
  from: CrossSheet;
  /** The producer's box. */
  fromSelector: string;
  to: CrossSheet;
  /** The consumer's port: the external's column. */
  toSelector: string;
  /**
   * Where the wire enters the port. `behind` is for a no-axis value drawn
   * behind its param: the bottom of the strip it shows left of the param,
   * as the param covers the middle of its bottom edge.
   */
  toSide: "top" | "bottom" | "behind";
  /** The consumer channel the wire runs through. */
  channel: number;
  fromId: string;
  toId: string;
}

/**
 * The open sheet and its own node that produce the external `node` of `to`:
 * the sheet of the target it is read from (its declaration of that id, or of
 * that name for an include alias, which has an id of its own), or, for an
 * includer's declaration an instance reads, the sheet that declares that id.
 */
function producerOf(
  sheets: readonly CrossSheet[],
  to: CrossSheet,
  node: ViewNode,
): { from: CrossSheet; producer: ViewNode } | null {
  const target = readTarget(to.key, node);
  const own = (sheet: CrossSheet, match: (n: ViewNode) => boolean): ViewNode | undefined =>
    sheet.model.nodes.find((n) => !isExternal(n) && match(n));
  if (target === null) {
    if (node.origin.kind !== "includer") return null;
    for (const from of sheets) {
      const producer = from === to ? undefined : own(from, (n) => n.id === node.id);
      if (producer) return { from, producer };
    }
    return null;
  }
  const from = sheets.find((s) => sameTarget(s.key, target));
  const producer =
    from && (own(from, (n) => n.id === node.id) ?? own(from, (n) => n.name === node.name));
  return from && producer ? { from, producer } : null;
}

/** Every external value whose producer is open. */
export function crossLinks(sheets: CrossSheet[]): CrossLink[] {
  const links: CrossLink[] = [];
  for (const to of sheets) {
    const tiers = scalarTierCount(to.layout);
    for (const node of to.model.nodes) {
      if (!isExternal(node)) continue;
      const found = producerOf(sheets, to, node);
      // A value a param receives is drawn behind that param, in its place.
      const standIn = to.layout.standIns.get(node.id);
      const column = to.layout.columns.get(standIn ?? node.id);
      if (!found || !column || !found.from.layout.columns.has(found.producer.id)) continue;
      const { from, producer } = found;
      const onTop = to.layout.bands[column.bandIndex]?.axis !== null;
      links.push({
        from,
        fromSelector: `.col[data-node="${producer.id}"]`,
        to,
        toSelector: `.col[data-node="${node.id}"]`,
        toSide: onTop ? "top" : standIn === undefined ? "bottom" : "behind",
        channel: onTop ? column.bandIndex : tiers,
        fromId: producer.id,
        toId: node.id,
      });
    }
  }
  return links;
}

/** Lanes the cross wires need in each channel of `sheet`, beyond its own. */
export function extraLanes(links: CrossLink[], sheet: CrossSheet): Map<number, number> {
  const lanes = new Map<number, number>();
  for (const link of links) {
    if (link.to === sheet) lanes.set(link.channel, (lanes.get(link.channel) ?? 0) + 1);
  }
  return lanes;
}

const GUTTER_PAD = 10;

/** The bottom of the strip a value behind its param shows left of that param. */
function behindOf(
  view: HTMLElement,
  selector: string,
  anchors: Anchors,
  origin: DOMRect,
  k: number,
): Port {
  const front = view
    .querySelector<HTMLElement>(selector)
    ?.parentElement?.querySelector<HTMLElement>(":scope > .col:not(.back)");
  if (!front) return anchors.bottom;
  const frontLeft = (front.getBoundingClientRect().left - origin.left) / k;
  return { x: (anchors.headLeft.x + frontLeft) / 2, y: anchors.bottom.y };
}

/**
 * Draw the cross wires on the stage-level svg. `ownLanes` is what each sheet's
 * own wires took per channel (returned by drawWires); cross wires take the
 * lanes below them.
 */
export function drawCrossWires(
  svg: SVGSVGElement,
  stage: HTMLElement,
  links: CrossLink[],
  ownLanes: ReadonlyMap<CrossSheet, ReadonlyMap<number, number>>,
): void {
  svg.replaceChildren();
  svg.setAttribute("width", String(stage.scrollWidth));
  svg.setAttribute("height", String(stage.scrollHeight));
  const defs = document.createElementNS(SVG_NS, "defs");
  defs.append(marker("cross-arrow", "arrow-idle"), marker("cross-arrow-lit", "arrow-lit"));
  svg.append(defs);
  const origin = stage.getBoundingClientRect();
  const k = scaleOf(stage, origin);
  const laneUsed = new Map<CrossSheet, Map<number, number>>();
  const gutterUsed = new Map<CrossSheet, number>();
  for (const [index, link] of links.entries()) {
    const a = anchorsOf(link.from.viewEl, link.fromSelector, origin, k);
    const b = anchorsOf(link.to.viewEl, link.toSelector, origin, k);
    const channel = link.to.viewEl.querySelector<HTMLElement>(
      `.channel[data-channel="${link.channel}"]`,
    );
    if (!a || !b || !channel) continue;
    const used = laneUsed.get(link.to) ?? new Map<number, number>();
    const lane = (ownLanes.get(link.to)?.get(link.channel) ?? 0) + (used.get(link.channel) ?? 0);
    used.set(link.channel, (used.get(link.channel) ?? 0) + 1);
    laneUsed.set(link.to, used);
    const y = laneYOf(channel, lane, origin, k);
    const gutter = gutterUsed.get(link.from) ?? 0;
    gutterUsed.set(link.from, gutter + 1);
    const paneRight = (link.from.paneEl.getBoundingClientRect().right - origin.left) / k;
    const gx = paneRight + GUTTER_PAD + gutter * LANE_GAP;
    const start = a.headRight;
    const end =
      link.toSide === "behind"
        ? behindOf(link.to.viewEl, link.toSelector, b, origin, k)
        : b[link.toSide];
    const points = [start, { x: gx, y: start.y }, { x: gx, y }, { x: end.x, y }, end];
    const path = document.createElementNS(SVG_NS, "path");
    path.setAttribute("d", roundedPath(points, 6));
    path.setAttribute("class", "wire cross");
    path.setAttribute("marker-end", "url(#cross-arrow)");
    path.dataset.from = link.fromId;
    path.dataset.to = link.toId;
    path.dataset.link = String(index);
    const dot = document.createElementNS(SVG_NS, "circle");
    dot.setAttribute("cx", String(start.x));
    dot.setAttribute("cy", String(start.y));
    dot.setAttribute("r", "2.5");
    dot.setAttribute("class", "wire-dot");
    dot.dataset.link = String(index);
    svg.append(path, dot);
  }
}

/** Light the drawn cross wires a trace runs along; `lit` flags the direct ones. */
export function lightCrossWires(
  svg: SVGSVGElement,
  links: readonly CrossLink[],
  lit: ReadonlyMap<CrossLink, boolean>,
): void {
  for (const w of svg.querySelectorAll<SVGElement>(".wire, .wire-dot")) {
    const link = links[Number(w.dataset.link)];
    const direct = link && lit.get(link);
    w.classList.toggle("lit", direct !== undefined);
    w.classList.toggle("direct", direct === true);
    if (w.classList.contains("wire")) {
      w.setAttribute("marker-end", `url(#cross-arrow${direct === undefined ? "" : "-lit"})`);
    }
  }
}
