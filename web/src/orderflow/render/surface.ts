// What the renderers need from a canvas, narrowed so tests can pass a fake
// context (jsdom has no canvas) and the renderers stay honest about what they
// call.

export type Ctx = Pick<
  CanvasRenderingContext2D,
  | "save" | "restore" | "setTransform" | "clearRect" | "fillRect" | "strokeRect" | "beginPath" | "moveTo" | "lineTo"
  | "arc" | "closePath" | "fill" | "stroke" | "fillText" | "measureText" | "putImageData" | "createImageData"
  | "setLineDash" | "rect" | "clip"
  | "fillStyle" | "strokeStyle" | "lineWidth" | "font" | "textAlign" | "textBaseline" | "globalAlpha" | "imageSmoothingEnabled"
> & {
  drawImage(image: unknown, sx: number, sy: number, sw: number, sh: number, dx: number, dy: number, dw: number, dh: number): void;
};

export interface CanvasLike {
  width: number;
  height: number;
  getContext(kind: "2d"): Ctx | null;
}

export type MakeCanvas = (width: number, height: number) => CanvasLike;

/** An offscreen canvas in the browser: OffscreenCanvas when there is one. */
export const browserCanvas: MakeCanvas = (width, height) => {
  if (typeof OffscreenCanvas !== "undefined") return new OffscreenCanvas(width, height) as unknown as CanvasLike;
  const c = document.createElement("canvas");
  c.width = width;
  c.height = height;
  return c as unknown as CanvasLike;
};

/**
 * Size a visible canvas for the device's pixel ratio and set the transform so
 * drawing is in CSS pixels. Returns false when the canvas has no size yet.
 */
export function fitCanvas(canvas: { width: number; height: number; style?: { width: string; height: string } }, ctx: Ctx, cssW: number, cssH: number, dpr: number): boolean {
  if (cssW <= 0 || cssH <= 0) return false;
  const ratio = Math.max(1, Math.min(4, dpr || 1));
  const w = Math.round(cssW * ratio), h = Math.round(cssH * ratio);
  if (canvas.width !== w) canvas.width = w;
  if (canvas.height !== h) canvas.height = h;
  if (canvas.style) {
    const sw = `${cssW}px`, sh = `${cssH}px`;
    if (canvas.style.width !== sw) canvas.style.width = sw;
    if (canvas.style.height !== sh) canvas.style.height = sh;
  }
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  return true;
}

/** Where things are on screen; the chart supplies it, tests use a straight line. */
export interface Coords {
  /** Plot width and height in CSS pixels. */
  readonly width: number;
  readonly height: number;
  /** A time in ms to x, or null when it cannot be placed. */
  timeToX(ms: number): number | null;
  /** A chart price to y, or null. */
  priceToY(price: number): number | null;
  yToPrice(y: number): number | null;
  /** The ms range on screen, or null before there is one. */
  visible(): { from: number; to: number } | null;
  /** Changes whenever the mapping changes (scroll, zoom, resize, rescale). */
  key(): string;
}

export function linearCoords(o: { from: number; to: number; width: number; height: number; lo: number; hi: number }): Coords {
  const span = o.to - o.from || 1, range = o.hi - o.lo || 1;
  return {
    width: o.width,
    height: o.height,
    timeToX: (ms) => ((ms - o.from) / span) * o.width,
    priceToY: (p) => ((o.hi - p) / range) * o.height,
    yToPrice: (y) => o.hi - (y / o.height) * range,
    visible: () => ({ from: o.from, to: o.to }),
    key: () => `${o.from}:${o.to}:${o.width}:${o.height}:${o.lo}:${o.hi}`,
  };
}
