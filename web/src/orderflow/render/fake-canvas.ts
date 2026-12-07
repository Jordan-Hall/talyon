// Test helper: a 2D context that records calls (jsdom has no canvas). Only
// tests import it.

import type { CanvasLike, Ctx, MakeCanvas } from "./surface";

export interface FakeCtx extends Ctx {
  calls: { name: string; args: unknown[] }[];
  count(name: string): number;
  texts(): string[];
  /** Calls are counted but not stored, for timing runs. */
  quiet: boolean;
}

export function fakeContext(): FakeCtx {
  const calls: { name: string; args: unknown[] }[] = [];
  const counts = new Map<string, number>();
  const props: Record<string, unknown> = { fillStyle: "#000", strokeStyle: "#000", lineWidth: 1, font: "", textAlign: "left", textBaseline: "alphabetic", globalAlpha: 1, imageSmoothingEnabled: true };
  const target = {
    calls,
    quiet: false,
    count: (name: string) => counts.get(name) ?? 0,
    texts: () => calls.filter((c) => c.name === "fillText").map((c) => String(c.args[0])),
    createImageData: (w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4), width: w, height: h, colorSpace: "srgb" }),
    measureText: (t: string) => ({ width: t.length * 6 }),
  } as Record<string, unknown>;
  return new Proxy(target, {
    get(t, key: string) {
      if (key in t) return t[key];
      if (key in props) return props[key];
      return (...args: unknown[]) => {
        counts.set(key, (counts.get(key) ?? 0) + 1);
        if (!(t.quiet as boolean)) calls.push({ name: key, args });
      };
    },
    set(t, key: string, value) {
      if (key === "quiet") t.quiet = value;
      else props[key] = value;
      return true;
    },
  }) as unknown as FakeCtx;
}

const METHODS = [
  "save", "restore", "setTransform", "clearRect", "fillRect", "strokeRect", "beginPath", "moveTo", "lineTo", "arc",
  "closePath", "fill", "stroke", "fillText", "putImageData", "setLineDash", "rect", "clip", "drawImage",
] as const;

/** A context whose calls do nothing but count, for timing runs. */
export function nullContext(): Ctx & { calls: number } {
  const ctx: Record<string, unknown> = {
    calls: 0, fillStyle: "#000", strokeStyle: "#000", lineWidth: 1, font: "", textAlign: "left", textBaseline: "alphabetic", globalAlpha: 1, imageSmoothingEnabled: true,
    createImageData: (w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4), width: w, height: h, colorSpace: "srgb" }),
    measureText: (t: string) => ({ width: t.length * 6 }),
  };
  for (const m of METHODS) ctx[m] = () => { (ctx.calls as number)++; };
  return ctx as unknown as Ctx & { calls: number };
}

export function nullCanvasFactory(): MakeCanvas {
  return (width, height) => {
    const ctx = nullContext();
    return { width, height, getContext: () => ctx };
  };
}

export function fakeCanvasFactory(): { make: MakeCanvas; made: { canvas: CanvasLike; ctx: FakeCtx }[] } {
  const made: { canvas: CanvasLike; ctx: FakeCtx }[] = [];
  return {
    made,
    make: (width, height) => {
      const ctx = fakeContext();
      const canvas = { width, height, getContext: () => ctx };
      made.push({ canvas, ctx });
      return canvas;
    },
  };
}
