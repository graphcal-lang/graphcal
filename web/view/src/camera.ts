// The canvas is a free sheet: the bars stay put, the stage pans and zooms.
// The arithmetic is pure (and tested); `Camera` puts it on the stage and
// owns the zoom controls: the mode buttons, the percent and its popover.

export interface CameraState {
  x: number;
  y: number;
  scale: number;
}

export const MIN_SCALE = 0.1;
export const MAX_SCALE = 4;

export function clampScale(scale: number): number {
  if (!Number.isFinite(scale)) return 1;
  return Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale));
}

/** Zoom to `scale` (clamped), keeping the canvas point (`px`, `py`) where it is. */
export function zoomAround(
  camera: CameraState,
  px: number,
  py: number,
  scale: number,
): CameraState {
  const next = clampScale(scale);
  return {
    x: px - ((px - camera.x) * next) / camera.scale,
    y: py - ((py - camera.y) * next) / camera.scale,
    scale: next,
  };
}

export interface Size {
  width: number;
  height: number;
}

/**
 * The stage scaled down (never up) to fit the canvas, centred. A canvas or
 * stage with no size (hidden, or empty) has nothing to fit: full size.
 */
export function overviewOf(canvas: Size, content: Size): CameraState {
  const sized = [canvas.width, canvas.height, content.width, content.height].every((n) => n > 0);
  const scale = sized
    ? Math.min(1, canvas.width / content.width, canvas.height / content.height)
    : 1;
  return {
    scale,
    x: Math.max(0, (canvas.width - content.width * scale) / 2),
    y: Math.max(0, (canvas.height - content.height * scale) / 2),
  };
}

/** At full size: a stage larger than the canvas shows its middle, not its left edge. */
export function centredOf(canvas: Size, content: Size): CameraState {
  return {
    scale: 1,
    x: content.width > canvas.width ? Math.round((canvas.width - content.width) / 2) : 0,
    y: content.height > canvas.height ? Math.round((canvas.height - content.height) / 2) : 0,
  };
}

/**
 * fit: text at full size; low-activity intermediate nodes are folded, one by
 * one, until the sheet fits the canvas, or until none are left to fold (then
 * it overflows and is panned). overview: everything open, the whole stage
 * scaled down to fit.
 */
/** A box on the screen: an element's bounding rectangle. */
export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/**
 * How far to pan so `target` lies inside `view` with `margin` to spare; zero
 * on an axis where it already does. A target larger than the view shows its
 * top left.
 */
export function panInto(view: Box, target: Box, margin: number): { dx: number; dy: number } {
  const along = (lo: number, hi: number, from: number, to: number): number => {
    if (from < lo + margin || to - from > hi - lo - 2 * margin) return lo + margin - from;
    return to > hi - margin ? hi - margin - to : 0;
  };
  return {
    dx: along(view.left, view.right, target.left, target.right),
    dy: along(view.top, view.bottom, target.top, target.bottom),
  };
}

export type Mode = "fit" | "overview";

export function isMode(value: string | undefined): value is Mode {
  return value === "fit" || value === "overview";
}

export interface CameraElements {
  canvas: HTMLElement;
  stage: HTMLElement;
  zoom: HTMLButtonElement;
  popover: HTMLElement;
  number: HTMLInputElement;
  modes: readonly HTMLButtonElement[];
}

export class Camera {
  private state: CameraState = { x: 0, y: 0, scale: 1 };
  /** Whether the camera was moved by hand: no mode is active any more, the percent is. */
  manual = false;
  private readonly els: CameraElements;
  private drag: { x: number; y: number; moved: boolean } | null = null;
  private readonly emptyClickListeners: (() => void)[] = [];

  constructor(els: CameraElements) {
    this.els = els;
    this.listen();
  }

  get scale(): number {
    return this.state.scale;
  }

  apply(): void {
    const { stage, zoom, number } = this.els;
    const { x, y, scale } = this.state;
    stage.style.transform = `translate(${x}px, ${y}px) scale(${scale})`;
    const percent = String(Math.round(scale * 100));
    zoom.textContent = `${percent}%`;
    if (document.activeElement !== number) number.value = percent;
  }

  /** Measuring needs an unscaled stage; `apply` puts the camera back. */
  unscale(): void {
    this.els.stage.style.transform = "";
  }

  set(state: CameraState): void {
    this.state = state;
    this.apply();
  }

  reset(): void {
    this.set({ x: 0, y: 0, scale: 1 });
  }

  /** Pan the stage by canvas pixels: the mode gives way, as for a drag. */
  panBy(dx: number, dy: number): void {
    if (dx === 0 && dy === 0) return;
    this.moved({ ...this.state, x: this.state.x + dx, y: this.state.y + dy });
  }

  /** A mode was applied: its button is active, the percent is not. */
  showMode(mode: Mode): void {
    this.manual = false;
    for (const b of this.els.modes) b.classList.toggle("active", b.dataset.mode === mode);
    this.els.zoom.classList.remove("active");
  }

  private moved(state: CameraState): void {
    this.set(state);
    this.manual = true;
    for (const b of this.els.modes) b.classList.remove("active");
    this.els.zoom.classList.add("active");
  }

  /** Zoom to an absolute scale, keeping the point under the canvas centre fixed. */
  zoomTo(scale: number): void {
    const { canvas } = this.els;
    this.moved(zoomAround(this.state, canvas.clientWidth / 2, canvas.clientHeight / 2, scale));
  }

  /** A click on the canvas outside every box, label and pane head. */
  onEmptyClick(listener: () => void): void {
    this.emptyClickListeners.push(listener);
  }

  /** Close the zoom popover. */
  closePopover(): void {
    this.els.popover.hidden = true;
  }

  private listen(): void {
    const { canvas, zoom, popover, number } = this.els;
    // Wheel: pan; with ctrl / cmd (or a trackpad pinch): zoom around the cursor.
    canvas.addEventListener(
      "wheel",
      (event) => {
        event.preventDefault();
        if (event.ctrlKey || event.metaKey) {
          const rect = canvas.getBoundingClientRect();
          const scale = this.state.scale * Math.exp(-event.deltaY * 0.01);
          this.moved(
            zoomAround(this.state, event.clientX - rect.left, event.clientY - rect.top, scale),
          );
        } else {
          const { x, y, scale } = this.state;
          this.moved({ x: x - event.deltaX, y: y - event.deltaY, scale });
        }
      },
      { passive: false },
    );
    // Drag on empty canvas: pan.
    canvas.addEventListener("pointerdown", (event) => {
      // Pointer capture would retarget the click to the canvas, so boxes, ruler
      // labels and pane headers never start a pan.
      const target = event.target as HTMLElement;
      if (event.button !== 0 || target.closest(".col, .ruler-inner, .pane-head")) return;
      this.drag = { x: event.clientX, y: event.clientY, moved: false };
      canvas.setPointerCapture(event.pointerId);
      canvas.classList.add("panning");
    });
    canvas.addEventListener("pointermove", (event) => {
      if (!this.drag) return;
      const { x, y, scale } = this.state;
      const dx = event.clientX - this.drag.x;
      const dy = event.clientY - this.drag.y;
      if (dx === 0 && dy === 0) return;
      this.drag = { x: event.clientX, y: event.clientY, moved: true };
      this.moved({ x: x + dx, y: y + dy, scale });
    });
    canvas.addEventListener("pointerup", () => {
      const clicked = this.drag !== null && !this.drag.moved;
      this.drag = null;
      canvas.classList.remove("panning");
      // Captured, the click reaches the canvas only: a press that did not pan is a click on nothing.
      if (clicked) for (const listener of this.emptyClickListeners) listener();
    });
    canvas.addEventListener("pointercancel", () => {
      this.drag = null;
      canvas.classList.remove("panning");
    });
    // Zoom popover: a number field.
    zoom.addEventListener("click", () => {
      popover.hidden = !popover.hidden;
      if (!popover.hidden) {
        const rect = zoom.getBoundingClientRect();
        popover.style.left = `${Math.min(rect.left, window.innerWidth - popover.offsetWidth - 8)}px`;
        popover.style.top = `${rect.bottom + 4}px`;
        number.focus();
        number.select();
      }
    });
    number.addEventListener("change", () => {
      const percent = Number(number.value);
      if (Number.isFinite(percent) && percent > 0) this.zoomTo(percent / 100);
    });
    number.addEventListener("keydown", (event) => {
      if (event.key === "Enter") number.blur();
    });
    document.addEventListener("pointerdown", (event) => {
      const target = event.target as HTMLElement;
      if (!popover.hidden && !popover.contains(target) && target !== zoom) popover.hidden = true;
    });
  }
}
