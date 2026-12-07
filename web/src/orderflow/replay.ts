// Market replay: past frames from the history endpoint played into a store at
// the speed the user picks, so the same views draw them as if live.

import { frameTime, sortForReplay } from "./api";
import type { Frame, MetaFrame } from "./frames";
import { OrderflowStore } from "./store";

export const SPEEDS = [1, 2, 5, 10, 30, 60] as const;
export type Speed = (typeof SPEEDS)[number];

export class Replay {
  readonly store: OrderflowStore;
  /** Where replay time is now, ms. */
  at: number;
  playing = false;
  speed: Speed = 1;
  private next = 0;
  private lastWall: number | null = null;

  private readonly frames: Frame[];

  constructor(frames: readonly Frame[], meta: MetaFrame, readonly from: number, readonly to: number) {
    this.frames = sortForReplay([...frames]);
    this.store = new OrderflowStore();
    this.store.push(meta);
    this.store.push({ k: "backlog_end", sym: meta.sym });
    this.at = from;
  }

  get done(): boolean { return this.next >= this.frames.length && this.at >= this.to; }

  /** Fraction played, 0 to 1. */
  get progress(): number { return this.to > this.from ? Math.min(1, (this.at - this.from) / (this.to - this.from)) : 1; }

  play(): void { if (this.done) this.seek(this.from); this.playing = true; this.lastWall = null; }
  pause(): void { this.playing = false; this.lastWall = null; }
  setSpeed(s: Speed): void { this.speed = s; }

  /** Jump to `ms`: the store is rebuilt from the start up to there. */
  seek(ms: number): void {
    const meta = this.store.meta;
    this.store.reset();
    if (meta) { this.store.push(meta); this.store.push({ k: "backlog_end", sym: meta.sym }); }
    this.next = 0;
    this.at = Math.max(this.from, Math.min(this.to, ms));
    this.feed();
  }

  /** Advance by wall-clock time; returns whether anything new was played. */
  tick(wallMs: number): boolean {
    if (!this.playing) { this.lastWall = wallMs; return false; }
    const step = this.lastWall === null ? 0 : Math.max(0, Math.min(1000, wallMs - this.lastWall));
    this.lastWall = wallMs;
    this.at = Math.min(this.to, this.at + step * this.speed);
    const fed = this.feed();
    if (this.at >= this.to) this.playing = false;
    return fed > 0;
  }

  private feed(): number {
    let n = 0;
    while (this.next < this.frames.length) {
      const f = this.frames[this.next]!;
      const t = frameTime(f);
      if (t > this.at) break;
      if (f.k !== "meta" && f.k !== "backlog_end" && f.k !== "gap") this.store.push(f);
      this.next++;
      n++;
    }
    return n;
  }
}
