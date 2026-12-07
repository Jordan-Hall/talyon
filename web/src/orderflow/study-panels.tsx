// Footprint, volume profile and replay panels. Footprint imbalances, profiles
// and merged bars come from the shared Rust studies (WASM); bid × ask, delta
// and volume cells draw straight from the bars when the module is older.

import { useEffect, useRef, useState } from "react";

import { friendlyError } from "../api/http";
import { footprint, mergeBars, OrderflowUnavailable, volumeProfile, type FootprintBar, type Profile } from "../wasm/orderflow";
import { fetchHistory, type Call } from "./api";
import type { DirectionColours } from "./colour";
import type { BarFrame, MetaFrame } from "./frames";
import { drawFootprint } from "./render/footprint";
import { drawProfile } from "./render/profile";
import { fitCanvas, type Ctx } from "./render/surface";
import { Replay, SPEEDS } from "./replay";
import type { FootprintMode, OrderflowSettings, ProfileRange } from "./settings";
import type { OrderflowStore } from "./store";

function useCanvas(draw: (ctx: Ctx, w: number, h: number) => void, height: number, deps: unknown[]) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const c = ref.current;
    const ctx = c?.getContext("2d") as Ctx | null | undefined;
    if (!c || !ctx) return;
    const w = c.parentElement?.clientWidth ?? 600;
    if (fitCanvas(c, ctx, w, height, window.devicePixelRatio || 1)) draw(ctx, w, height);
  }, deps);
  return ref;
}

const MODES: { id: FootprintMode; label: string }[] = [
  { id: "bidask", label: "Sold × bought" },
  { id: "delta", label: "Delta" },
  { id: "volume", label: "Volume" },
  { id: "imbalance", label: "Imbalance" },
];

export function FootprintPanel({ store, meta, offset, decimals, settings, onSettings, colours, tick }: {
  store: OrderflowStore; meta: MetaFrame; offset: number; decimals: number; settings: OrderflowSettings;
  onSettings: (s: OrderflowSettings) => void; colours: DirectionColours; tick: number;
}) {
  const [bars, setBars] = useState<BarFrame[]>([]);
  const [analysis, setAnalysis] = useState<FootprintBar[] | null>(null);
  const [note, setNote] = useState("");
  const rev = store.rev.bars;
  useEffect(() => {
    let live = true;
    const source = store.bars.slice(-240);
    const minutes = settings.barMinutes;
    const tickSize = source.at(-1)?.tick ?? 100;
    (async () => {
      let merged: BarFrame[] = source;
      if (minutes > 1) {
        try { merged = await mergeBars(source, minutes * 60_000, tickSize); }
        catch (e) {
          if (!live) return;
          setNote(e instanceof OrderflowUnavailable ? `${e.message} Showing 1-minute bars until then.` : friendlyError(e));
          merged = source;
        }
      }
      if (!live) return;
      setBars(merged);
      try {
        const a = await footprint(merged, { ratio_pct: settings.ratioPct, min_qty: 0, stack: settings.stack });
        if (live) { setAnalysis(a); if (minutes === 1 || merged !== source) setNote(""); }
      } catch (e) {
        if (!live) return;
        setAnalysis(null);
        setNote(e instanceof OrderflowUnavailable ? (settings.footprintMode === "imbalance" ? e.message : "") : friendlyError(e));
      }
    })();
    return () => { live = false; };
    // Recompute when bars change, at most as often as the parent ticks.
  }, [rev, tick, settings.barMinutes, settings.ratioPct, settings.stack, settings.footprintMode]);
  const ref = useCanvas((ctx, w, h) => {
    drawFootprint(ctx, w, h, { meta, bars, analysis: analysis && analysis.length === bars.length ? analysis : null, mode: settings.footprintMode, offset, decimals, colours });
  }, 460, [bars, analysis, settings.footprintMode, offset, colours]);
  return (
    <section className="of-footprint" aria-labelledby="of-fp-title">
      <h3 id="of-fp-title">Footprint</h3>
      <div className="of-controls">
        <div className="segmented" role="group" aria-label="What each cell shows">
          {MODES.map((m) => (
            <button key={m.id} type="button" aria-pressed={settings.footprintMode === m.id} onClick={() => onSettings({ ...settings, footprintMode: m.id })}>
              {settings.footprintMode === m.id ? "✓ " : ""}{m.label}
            </button>
          ))}
        </div>
        <div className="segmented" role="group" aria-label="Bar length">
          {([1, 5, 15, 60] as const).map((m) => (
            <button key={m} type="button" aria-pressed={settings.barMinutes === m} onClick={() => onSettings({ ...settings, barMinutes: m })}>
              {settings.barMinutes === m ? "✓ " : ""}{m === 60 ? "1 hour" : `${m} min`}
            </button>
          ))}
        </div>
      </div>
      {note && <p className="of-muted" role="status">{note}</p>}
      {!bars.length ? <p className="of-muted">Footprint bars appear as trades come in, one per minute.</p> : <div className="of-canvas-wrap"><canvas ref={ref} role="img" aria-label="Footprint bars" /></div>}
      <p className="of-legend">Each cell: what sold at the bid × what bought at the ask at that price. Heavy outline: the bar's point of control. In imbalance mode ▲ marks buying {settings.ratioPct / 100}× the selling one price below, ▼ the reverse; a band marks {settings.stack} or more in a row.</p>
    </section>
  );
}

const DAY = 86_400_000;

export function profileBars(bars: readonly BarFrame[], range: ProfileRange, visible: { from: number; to: number } | null, fixed: { from: number; to: number }, now: number): BarFrame[] {
  if (range === "session") {
    const start = Math.floor(now / DAY) * DAY;
    return bars.filter((b) => b.t >= start);
  }
  const r = range === "visible" ? visible : fixed;
  if (!r || !(r.to > r.from)) return [];
  return bars.filter((b) => b.t + b.d > r.from && b.t < r.to);
}

export function ProfilePanel({ store, meta, offset, decimals, settings, onSettings, colours, visible, tick, onDevPoc }: {
  store: OrderflowStore; meta: MetaFrame; offset: number; decimals: number; settings: OrderflowSettings; onSettings: (s: OrderflowSettings) => void;
  colours: DirectionColours; visible: { from: number; to: number } | null; tick: number; onDevPoc: (d: [number, number][] | null) => void;
}) {
  const [profile, setProfile] = useState<Profile | null>(null);
  const [note, setNote] = useState("");
  const visKey = visible ? `${Math.round(visible.from / 60_000)}:${Math.round(visible.to / 60_000)}` : "";
  useEffect(() => {
    let live = true;
    const bars = profileBars(store.bars, settings.profileRange, visible, { from: settings.profileFrom, to: settings.profileTo }, Date.now());
    if (!bars.length) { setProfile(null); onDevPoc(null); setNote(settings.profileRange === "fixed" ? "Choose a start and end inside the loaded hour." : "The profile fills in as trades come in."); return; }
    volumeProfile(bars, bars.at(-1)!.tick, 70).then((p) => {
      if (!live) return;
      setProfile(p); setNote("");
      onDevPoc(bars.flatMap((b, i) => { const poc = p.developing_poc[i]; return poc === null || poc === undefined ? [] : [[b.t + b.d, poc] as [number, number]]; }));
    }).catch((e: unknown) => { if (live) { setProfile(null); onDevPoc(null); setNote(e instanceof OrderflowUnavailable ? e.message : friendlyError(e)); } });
    return () => { live = false; };
  }, [store.rev.bars, tick, settings.profileRange, settings.profileFrom, settings.profileTo, visKey]);
  useEffect(() => () => onDevPoc(null), [onDevPoc]);
  const ref = useCanvas((ctx, w, h) => { if (profile) drawProfile(ctx, w, h, { meta, profile, offset, decimals, colours }); }, 380, [profile, offset, colours]);
  const local = (ms: number) => (ms > 0 ? new Date(ms - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 16) : "");
  return (
    <section className="of-profile" aria-labelledby="of-pr-title">
      <h3 id="of-pr-title">Volume profile</h3>
      <div className="of-controls">
        <div className="segmented" role="group" aria-label="Profile range">
          {([["session", "Today"], ["visible", "On screen"], ["fixed", "Fixed range"]] as const).map(([id, label]) => (
            <button key={id} type="button" aria-pressed={settings.profileRange === id} onClick={() => onSettings({ ...settings, profileRange: id })}>
              {settings.profileRange === id ? "✓ " : ""}{label}
            </button>
          ))}
        </div>
        {settings.profileRange === "fixed" && (
          <>
            <label>From<input type="datetime-local" value={local(settings.profileFrom)} onChange={(e) => onSettings({ ...settings, profileFrom: new Date(e.target.value).getTime() || 0 })} /></label>
            <label>To<input type="datetime-local" value={local(settings.profileTo)} onChange={(e) => onSettings({ ...settings, profileTo: new Date(e.target.value).getTime() || 0 })} /></label>
          </>
        )}
      </div>
      {note && <p className="of-muted" role="status">{note}</p>}
      {profile && <div className="of-canvas-wrap"><canvas ref={ref} role="img" aria-label="Volume profile" /></div>}
      <p className="of-legend">POC: the price with the most volume. Value area: the prices holding 70% of it. The dotted line on the chart is where the POC was as the range built up.</p>
    </section>
  );
}

export function ReplayPanel({ call, meta, venues, settings, replay, onReplay, onAdvance }: {
  call: Call; meta: MetaFrame; venues: readonly number[]; settings: OrderflowSettings; replay: Replay | null; onReplay: (r: Replay | null) => void;
  /** Called whenever replay time moves, so the views redraw. */
  onAdvance: () => void;
}) {
  const now = Date.now();
  const local = (ms: number) => new Date(ms - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
  const [from, setFrom] = useState(local(now - 30 * 60_000));
  const [to, setTo] = useState(local(now));
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const [, setFrame] = useState(0);
  useEffect(() => {
    if (!replay) return;
    let raf = 0;
    const step = (t: number) => {
      if (replay.tick(t)) onAdvance();
      raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    const slow = setInterval(() => setFrame((x) => x + 1), 500);
    return () => { cancelAnimationFrame(raf); clearInterval(slow); };
  }, [replay, onAdvance]);
  async function load() {
    const a = new Date(from).getTime(), b = new Date(to).getTime();
    if (!(b > a)) { setNote("Choose an end after the start."); return; }
    if (b - a > 6 * 3_600_000) { setNote("Replay up to 6 hours at a time."); return; }
    setBusy(true); setNote("");
    try {
      const h = await fetchHistory(call, { sym: meta.sym, from: a, to: b, venues, kinds: ["heat", "trades", "bar", "mark", "tape"], res: settings.heatRes });
      if (!h.frames.length) { setNote("No recorded order flow in that range."); return; }
      const r = new Replay(h.frames, meta, a, b);
      r.seek(a);
      onReplay(r);
      setNote(h.truncated ? "The server sent the first part of that range only." : "");
    } catch (e) {
      setNote(`Could not load that range. ${friendlyError(e)}`);
    } finally {
      setBusy(false);
    }
  }
  const at = replay ? new Date(replay.at).toLocaleTimeString() : "";
  return (
    <section className="of-replay" aria-labelledby="of-rp-title">
      <h3 id="of-rp-title">Market replay</h3>
      {!replay ? (
        <div className="of-controls">
          <label>From<input type="datetime-local" value={from} onChange={(e) => setFrom(e.target.value)} /></label>
          <label>To<input type="datetime-local" value={to} onChange={(e) => setTo(e.target.value)} /></label>
          <button type="button" className="button primary" disabled={busy} onClick={() => void load()}>{busy ? "Loading the range…" : "Load the range"}</button>
        </div>
      ) : (
        <>
          <p role="status">Replaying: {at} · {Math.round(replay.progress * 100)}% · the chart, ladder and tape show this moment, not now.</p>
          <div className="of-controls">
            <button type="button" className="button primary" onClick={() => { if (replay.playing) replay.pause(); else replay.play(); setFrame((x) => x + 1); }}>
              {replay.playing ? "❚❚ Pause" : "▶ Play"}
            </button>
            <div className="segmented" role="group" aria-label="Replay speed">
              {SPEEDS.map((s) => (
                <button key={s} type="button" aria-pressed={replay.speed === s} onClick={() => { replay.setSpeed(s); setFrame((x) => x + 1); }}>
                  {replay.speed === s ? "✓ " : ""}{s}×
                </button>
              ))}
            </div>
            <label>Position
              <input type="range" min={0} max={1000} value={Math.round(replay.progress * 1000)} onChange={(e) => { replay.seek(replay.from + ((replay.to - replay.from) * Number(e.target.value)) / 1000); onAdvance(); setFrame((x) => x + 1); }} />
            </label>
            <button type="button" className="button" onClick={() => onReplay(null)}>Back to live</button>
          </div>
        </>
      )}
      {note && <p className="of-muted" role="status">{note}</p>}
    </section>
  );
}
