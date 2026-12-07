// One requestAnimationFrame loop for the order-flow canvases. Nothing is
// drawn unless something changed (a dirty flag), and never more often than
// the frame-rate cap. The scheduler is injectable for tests.

export interface Scheduler {
  request(cb: (now: number) => void): number;
  cancel(handle: number): void;
  now(): number;
}

export const browserScheduler: Scheduler = {
  request: (cb) => (typeof requestAnimationFrame === "function" ? requestAnimationFrame(cb) : (setTimeout(() => cb(performance.now()), 16) as unknown as number)),
  cancel: (h) => (typeof cancelAnimationFrame === "function" ? cancelAnimationFrame(h) : clearTimeout(h)),
  now: () => performance.now(),
};

export class FrameLoop {
  private pending: number | null = null;
  private dirty = false;
  private last = -Infinity;
  private stopped = false;
  /** How long the last draws took, ms (newest last, at most 120). */
  readonly timings: number[] = [];

  constructor(
    private readonly draw: (now: number) => void,
    private fpsCap = 60,
    private readonly scheduler: Scheduler = browserScheduler,
  ) {}

  setCap(fps: number): void {
    this.fpsCap = Math.max(30, Math.min(120, fps));
  }

  /** Something changed: draw on the next allowed frame. */
  invalidate(): void {
    if (this.stopped) return;
    this.dirty = true;
    if (this.pending === null) this.pending = this.scheduler.request(this.tick);
  }

  stop(): void {
    this.stopped = true;
    if (this.pending !== null) this.scheduler.cancel(this.pending);
    this.pending = null;
  }

  /** Mean draw time over the kept timings, ms. */
  meanMs(): number {
    return this.timings.length ? this.timings.reduce((a, b) => a + b, 0) / this.timings.length : 0;
  }

  private readonly tick = (now: number): void => {
    this.pending = null;
    if (this.stopped || !this.dirty) return;
    // A small allowance so a 60 Hz display is not halved by timer jitter.
    if (now - this.last < 1000 / this.fpsCap - 2) {
      this.pending = this.scheduler.request(this.tick);
      return;
    }
    this.last = now;
    this.dirty = false;
    const t0 = this.scheduler.now();
    this.draw(now);
    this.timings.push(this.scheduler.now() - t0);
    if (this.timings.length > 120) this.timings.shift();
  };
}
