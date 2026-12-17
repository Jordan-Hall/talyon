// The Strategy lab's builder: one strategy, seven steps, editing the
// strategy document in place (see strategy-builder.ts for the rules).
import { useRef, useState, type ReactNode } from "react";
import { BacktestResult } from "./backtest-result";
import { SweepPanel } from "./sweep-panel";
import type { SweepChoice } from "./strategy-sessions";
import type { Json } from "../api/trading";
import {
  CANDLE_PATTERNS, ENTRY_KINDS, EXITS_NOTE, EXIT_DEFAULTS, LEVEL_KINDS, MAX_ALSO, MAX_CONFIRMATIONS,
  MAX_WITHIN_BARS, PYRAMID_DEFAULTS, offered, RUN_MODES, STEPS, STOP_MODES, STRUCTURE_KINDS, STRUCTURE_LEVEL_KINDS, STRUCTURE_NOTE, TIMEFRAMES,
  atStructure, chooseStop, chooseTarget, setStopField, setTargetField, setTargetR, targetChoice, targetR, ownAim,
  FLOW_BITCOIN_ONLY, FLOW_HINT, addConfirmation, addTrigger, confirmationKinds, flowAllowed, flowProblem, maxFlowBars, combineMode, confirmationLabel, defaultConfirmation, defaultEntry, entryLabel,
  exitOn, removeConfirmation, removeTrigger, runMode, setCombine, setExitField, setPyramidField, setRunMode, setTrigger,
  setWithinBars, stepProblems, strategyMarkets, strategySummary, toggleExit, triggers, updateConfirmation,
  type Doc, type ExitPart, SMT_PEERS, VWAP_ANCHORS, VWAP_MODES, MW_WAYS, MA_TYPES,
  MAX_EXIT_CANDLES, MIN_EXIT_CANDLES, MIN_EXIT_AFTER, GUARD_FIELDS, ROLLOVER_LINE, guardsChanged, setGuardField, setupChoices, OPEN_MINUTES, SESSION_ZONES, SETUP_FIELDS, chooseSetup, openMinute, setModelField,
  startBalanceFor, parseStartBalance, startBalanceProblem, type BacktestMoney } from "./strategy-builder";

function obj(value: Json | undefined): Doc {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : {};
}
function docs(value: Json | undefined): Doc[] { return Array.isArray(value) ? value.map(obj) : []; }
function num(value: Json | undefined, fallback = 0) { return typeof value === "number" ? value : fallback; }
function str(value: Json | undefined) { return typeof value === "string" ? value : ""; }
const read = (value: string) => (value === "" ? 0 : Number(value));

function NumberField({ label, value, onChange, min = 0, max, step = "any" }: {
  label: string; value: number; onChange: (n: number) => void; min?: number | undefined; max?: number | undefined; step?: string | undefined;
}) {
  return (
    <label>
      {label}
      <input type="number" min={min} max={max} step={step} value={value} onChange={(e) => onChange(read(e.target.value))} />
    </label>
  );
}
function Select({ label, value, options, onChange }: {
  label: string; value: string; options: readonly (readonly [string, string])[]; onChange: (v: string) => void;
}) {
  const all = options.some(([v]) => v === value) ? options : [...options, [value, value] as const];
  return (
    <label>
      {label}
      <select value={value} onChange={(e) => onChange(e.target.value)}>
        {all.map(([v, text]) => <option key={v} value={v}>{text}</option>)}
      </select>
    </label>
  );
}

export function RunModeChoice({ strategy, onChange, name }: { strategy: Doc; onChange: (s: Doc) => void; name: string }) {
  const mode = runMode(strategy);
  return (
    <fieldset className="strategy-run-mode">
      <legend>When the setup appears</legend>
      {RUN_MODES.map(([value, label, line]) => (
        <label key={value}>
          <input type="radio" name={name} checked={mode === value} onChange={() => onChange(setRunMode(strategy, value))} /> {label}
          <span className="trading-muted"> · {line}</span>
        </label>
      ))}
    </fieldset>
  );
}

/** A tested setup: which one, and the named systems' own settings. */
function ResearchFields({ entry, timeframe, symbols, onChange }: { entry: Doc; timeframe: string; symbols: string[]; onChange: (e: Doc) => void }) {
  const model = obj(entry.model);
  const setup = str(model.setup) || "trend_pullback";
  const start = openMinute(model);
  const setStart = (minute: number) => onChange(setModelField(entry, "session_start_utc", minute));
  return <>
    <Select label="Setup" value={setup} options={setupChoices(timeframe, symbols, setup)} onChange={(v) => onChange(chooseSetup(entry, v))} />
    {setup === "session_breakout" && <>
      <NumberField label="Opens at (hour)" min={0} max={23} step="1" value={Math.floor(start / 60)} onChange={(n) => setStart(n * 60 + (start % 60))} />
      <Select label="Minutes past the hour" value={String(start % 60)} options={OPEN_MINUTES} onChange={(v) => setStart(Math.floor(start / 60) * 60 + Number(v))} />
      <Select label="On the clock of" value={str(model.session_zone) || "fixed"} options={SESSION_ZONES} onChange={(v) => onChange(setModelField(entry, "session_zone", v))} />
    </>}
    {(SETUP_FIELDS[setup] ?? []).map((f) => (
      <NumberField key={f.key} label={f.label} min={f.min} max={f.max} step={String(f.step)} value={num(model[f.key], f.engine)}
        onChange={(n) => onChange(setModelField(entry, f.key, n))} />
    ))}
  </>;
}

function TriggerFields({ entry, main, timeframe = "", symbols = [], onChange }: { entry: Doc; main: boolean; timeframe?: string; symbols?: string[]; onChange: (e: Doc) => void }) {
  const kind = str(entry.kind);
  const kinds = offered(ENTRY_KINDS.filter((k) => main || k.kind === kind || (!k.mainOnly && k.kind !== "vwap")).map((k) => [k.kind, k.label] as const), kind);
  const picked = Array.isArray(entry.kinds) ? entry.kinds.filter((k): k is string => typeof k === "string") : [];
  return (
    <div className="trading-grid">
      <Select label={main ? "Main trigger" : "Trigger"} value={kind} options={kind === "h1_breakout" ? [...kinds, ["h1_breakout", "Hourly breakout"]] : kinds}
        onChange={(v) => onChange(defaultEntry(v))} />
      {kind === "structure_break" && (
        <div className="trading-toolbar" role="group" aria-label="Which breaks">
          {STRUCTURE_KINDS.map(([v, label]) => (
            <label key={v}>
              <input type="checkbox" checked={picked.includes(v)}
                onChange={(e) => onChange({ ...entry, kinds: e.target.checked ? [...picked, v] : picked.filter((k) => k !== v) })} />
              {label}
            </label>
          ))}
        </div>
      )}
      {kind === "level_bounce" && (
        <NumberField label="Touches the level needs" min={1} step="1" value={num(entry.min_touches, 2)} onChange={(n) => onChange({ ...entry, min_touches: n })} />
      )}
      {kind === "trend_line_break" && (
        <NumberField label="Lowest trend line score" value={num(entry.min_score, 0.5)} onChange={(n) => onChange({ ...entry, min_score: n })} />
      )}
      {kind === "research" && <ResearchFields entry={entry} timeframe={timeframe} symbols={symbols} onChange={onChange} />}
      {kind === "vwap" && <>
        <Select label="How" value={str(entry.mode) || "pullback"} options={offered(VWAP_MODES, str(entry.mode) || "pullback")}
          onChange={(v) => onChange({ ...entry, mode: v, band: v === "fade" ? Math.max(num(entry.band, 0), 2) : num(entry.band, 0) })} />
        <Select label="VWAP from" value={str(entry.anchor) || "day"} options={VWAP_ANCHORS} onChange={(v) => onChange({ ...entry, anchor: v })} />
        <NumberField label="Band (deviations from VWAP)" min={entry.mode === "fade" ? 1 : 0} max={4} value={num(entry.band, 0)} onChange={(n) => onChange({ ...entry, band: n })} />
      </>}
      {kind === "double_pattern" && <>
        <Select label="Way in" value={str(entry.way) || "break"} options={MW_WAYS} onChange={(v) => onChange({ ...entry, way: v })} />
        <NumberField label="Tops this close (ATR)" min={0.05} max={3} value={num(entry.tolerance_atr, 0.3)} onChange={(n) => onChange({ ...entry, tolerance_atr: n })} />
        <NumberField label="Tops above the line (ATR)" min={0.2} max={10} value={num(entry.depth_atr, 1)} onChange={(n) => onChange({ ...entry, depth_atr: n })} />
        <NumberField label="Second top within (candles)" min={10} max={500} step="1" value={num(entry.lookback, 60)} onChange={(n) => onChange({ ...entry, lookback: n })} />
      </>}
      {kind === "ma_cross" && <>
        <NumberField label="Fast average (candles)" min={1} max={499} step="1" value={num(entry.fast, 9)} onChange={(n) => onChange({ ...entry, fast: n })} />
        <Select label="Fast average" value={str(entry.fast_ma) || "ema"} options={MA_TYPES} onChange={(v) => onChange({ ...entry, fast_ma: v })} />
        <NumberField label="Slow average (candles)" min={2} max={500} step="1" value={num(entry.slow, 21)} onChange={(n) => onChange({ ...entry, slow: n })} />
        <Select label="Slow average" value={str(entry.slow_ma) || "ema"} options={MA_TYPES} onChange={(v) => onChange({ ...entry, slow_ma: v })} />
        <label><input type="checkbox" checked={entry.buy !== false} onChange={(e) => onChange({ ...entry, buy: e.target.checked })} /> Take buys</label>
        <label><input type="checkbox" checked={entry.sell !== false} onChange={(e) => onChange({ ...entry, sell: e.target.checked })} /> Take sells</label>
      </>}
      {kind === "order_block" && <>
        <NumberField label="Oldest block (candles)" min={5} max={2000} step="1" value={num(entry.max_age, 120)} onChange={(n) => onChange({ ...entry, max_age: n })} />
        <NumberField label="Swing size (candles each side)" min={1} max={20} step="1" value={num(entry.pivot, 2)} onChange={(n) => onChange({ ...entry, pivot: n })} />
        <label><input type="checkbox" checked={entry.fresh !== false} onChange={(e) => onChange({ ...entry, fresh: e.target.checked })} /> First return only</label>
      </>}
      {kind === "smt" && <>
        <Select label="Correlated peer" value={str(entry.peer) || "USDJPY"} options={SMT_PEERS} onChange={(v) => onChange({ ...entry, peer: v })} />
        <NumberField label="Swing lookback (candles)" min={5} max={200} step="1" value={num(entry.lookback, 20)} onChange={(n) => onChange({ ...entry, lookback: n })} />
        <label><input type="checkbox" checked={entry.inverted === true} onChange={(e) => onChange({ ...entry, inverted: e.target.checked })} /> Inverse correlation (e.g. EUR/USD or Gold vs USD/JPY)</label>
        <label><input type="checkbox" checked={entry.require_full_engulfing !== false} onChange={(e) => onChange({ ...entry, require_full_engulfing: e.target.checked })} /> Require full engulfing candle</label>
        <label><input type="checkbox" checked={entry.two_swing_stop !== false} onChange={(e) => onChange({ ...entry, two_swing_stop: e.target.checked })} /> Two-swing invalidation stop</label>
        <label><input type="checkbox" checked={entry.require_htf_irl !== false} onChange={(e) => onChange({ ...entry, require_htf_irl: e.target.checked })} /> Require higher-timeframe FVG (IRL)</label>
      </>}
    </div>
  );
}

function ConfirmationFields({ c, strategy, timeframe, onChange }: { c: Doc; strategy: Doc; timeframe: string; onChange: (c: Doc) => void }) {
  const kind = str(c.kind);
  const set = (field: string, value: Json) => onChange({ ...c, [field]: value });
  const frames = TIMEFRAMES.map((t) => [t, t] as const);
  return (
    <div className="trading-grid">
      <Select label="Check" value={kind} options={confirmationKinds(strategy, kind)} onChange={(v) => onChange(defaultConfirmation(v, timeframe))} />
      {kind === "ema_trend" && <>
        <NumberField label="Fast EMA" min={1} max={499} step="1" value={num(c.fast)} onChange={(n) => set("fast", n)} />
        <NumberField label="Slow EMA" min={2} max={500} step="1" value={num(c.slow)} onChange={(n) => set("slow", n)} />
        <Select label="On timeframe" value={str(c.timeframe)} options={[["", `The strategy's (${timeframe || "not set"})`], ...frames]} onChange={(v) => set("timeframe", v)} />
      </>}
      {kind === "rsi" && <>
        <NumberField label="RSI period" min={2} max={200} step="1" value={num(c.period, 14)} onChange={(n) => set("period", n)} />
        <NumberField label="Lowest" max={100} value={num(c.min)} onChange={(n) => set("min", n)} />
        <NumberField label="Highest" max={100} value={num(c.max)} onChange={(n) => set("max", n)} />
        <label><input type="checkbox" checked={c.mirror !== false} onChange={(e) => set("mirror", e.target.checked)} /> Mirror the band for sells</label>
      </>}
      {kind === "atr_band" && <>
        <NumberField label="ATR period" min={1} max={200} step="1" value={num(c.period, 14)} onChange={(n) => set("period", n)} />
        <NumberField label="At least (pips)" value={num(c.min_pips)} onChange={(n) => set("min_pips", n)} />
        <NumberField label="At most (pips, 0 = no limit)" value={num(c.max_pips)} onChange={(n) => set("max_pips", n)} />
      </>}
      {kind === "htf_bias" && <Select label="Bigger timeframe" value={str(c.timeframe)} options={frames} onChange={(v) => set("timeframe", v)} />}
      {kind === "near_level" && <>
        <Select label="Level" value={str(c.levels)} options={LEVEL_KINDS.map(([v, w]) => [v, w.charAt(0).toUpperCase() + w.slice(1)] as const)} onChange={(v) => set("levels", v)} />
        <NumberField label="Within (ATR)" max={20} value={num(c.max_atr)} onChange={(n) => set("max_atr", n)} />
      </>}
      {kind === "away_from_level" && <NumberField label="No level within (ATR)" max={20} value={num(c.max_atr)} onChange={(n) => set("max_atr", n)} />}
      {kind === "away_from_opposing_fvg" && <>
        <NumberField label="No opposing FVG within (ATR)" max={20} value={num(c.max_atr, 1.5)} onChange={(n) => set("max_atr", n)} />
        <Select label="Also check timeframe" value={str(c.timeframe)} options={[["", "Strategy timeframe only"], ...frames]} onChange={(v) => set("timeframe", v)} />
      </>}
      {kind === "candle" && (
        <Select label="Pattern" value={str(c.pattern)} options={CANDLE_PATTERNS.map(([v, w]) => [v, w.charAt(0).toUpperCase() + w.slice(1)] as const)} onChange={(v) => set("pattern", v)} />
      )}
      {kind === "vwap_side" && <Select label="VWAP from" value={str(c.anchor) || "day"} options={VWAP_ANCHORS} onChange={(v) => set("anchor", v)} />}
      {kind === "flow" && <>
        <NumberField label="Candles to add up" min={1} max={maxFlowBars(timeframe)} step="1" value={num(c.bars, 3)} onChange={(n) => set("bars", n)} />
        <p className="trading-muted" role="note">{flowProblem({ ...strategy, confirmations: [c] }) ?? FLOW_HINT}</p>
      </>}
      {kind === "volume" && <>
        <NumberField label="At least (× average)" min={1} max={10} value={num(c.min, 1.5)} onChange={(n) => set("min", n)} />
        <NumberField label="Average of (candles)" min={5} max={200} step="1" value={num(c.lookback, 20)} onChange={(n) => set("lookback", n)} />
      </>}
      {kind === "rsi_divergence" && <>
        <NumberField label="RSI period" min={2} max={100} step="1" value={num(c.period, 14)} onChange={(n) => set("period", n)} />
        <NumberField label="Latest high within (candles)" min={1} max={100} step="1" value={num(c.recent, 10)} onChange={(n) => set("recent", n)} />
        <NumberField label="Against the (candles) before" min={10} max={300} step="1" value={num(c.lookback, 40)} onChange={(n) => set("lookback", n)} />
      </>}
      {kind === "in_order_block" && <>
        <NumberField label="Oldest block (candles)" min={5} max={2000} step="1" value={num(c.max_age, 120)} onChange={(n) => set("max_age", n)} />
        <NumberField label="Swing size (candles each side)" min={1} max={20} step="1" value={num(c.pivot, 2)} onChange={(n) => set("pivot", n)} />
      </>}
      {kind === "when_near" && (() => {
        const picked = Array.isArray(c.zones) ? c.zones.filter((z): z is string => typeof z === "string") : ["period_levels", "fvg"];
        const req = obj(c.require);
        const reqKind = str(req.kind) || "candle";
        return <>
          <div className="trading-toolbar" role="group" aria-label="Zones requiring confirmation">
            {LEVEL_KINDS.map(([zk, zl]) => (
              <label key={zk}>
                <input
                  type="checkbox"
                  checked={picked.includes(zk)}
                  onChange={(e) => {
                    const next = e.target.checked ? [...picked, zk] : picked.filter((x) => x !== zk);
                    if (next.length > 0) set("zones", next);
                  }}
                />
                {zl}
              </label>
            ))}
          </div>
          <NumberField label="Zone proximity (ATR)" min={0.1} max={20} value={num(c.max_atr, 0.75)} onChange={(n) => set("max_atr", n)} />
          <Select
            label="Then require"
            value={reqKind}
            options={confirmationKinds(strategy, reqKind).filter(([k]) => !["when_near", "any_of"].includes(k))}
            onChange={(v) => set("require", defaultConfirmation(v, timeframe))}
          />
          {reqKind === "candle" && (
            <Select
              label="Candle pattern"
              value={str(req.pattern) || "strong_close"}
              options={CANDLE_PATTERNS.map(([v, w]) => [v, w.charAt(0).toUpperCase() + w.slice(1)] as const)}
              onChange={(v) => set("require", { ...req, pattern: v })}
            />
          )}
        </>;
      })()}
      {kind === "any_of" && (() => {
        const list = docs(c.checks);
        return <>
          <NumberField label="At least (checks must pass)" min={1} max={Math.max(1, list.length)} step="1" value={num(c.min_pass, 1)} onChange={(n) => set("min_pass", n)} />
          <p className="trading-muted">{list.map((ch) => confirmationLabel(ch, timeframe)).join(" OR ")}</p>
        </>;
      })()}
    </div>
  );
}

function KindPicker({ label, kinds, fallback, onChange }: { label: string; kinds: Json | undefined; fallback: string[]; onChange: (kinds: string[]) => void }) {
  const picked = Array.isArray(kinds) ? kinds.filter((k): k is string => typeof k === "string") : fallback;
  return (
    <div className="trading-toolbar" role="group" aria-label={label}>
      <span>{label}</span>
      {STRUCTURE_LEVEL_KINDS.map(([v, text]) => (
        <label key={v}>
          <input type="checkbox" checked={picked.includes(v)} onChange={(e) => onChange(e.target.checked ? [...picked, v] : picked.filter((k) => k !== v))} />
          {text}
        </label>
      ))}
    </div>
  );
}

const EXIT_PARTS: [ExitPart, string, string][] = [
  ["breakeven", "Move stop to break-even", "Moves the stop to the entry, plus the lock, once the trade is this many R ahead."],
  ["trail", "Trail the stop", "Follows price at this distance once the trade is this many R ahead; it only tightens."],
  ["level", "Stop the target short of a day/week/month level", "Brings the target in to just before the first previous day, week or month level on the way."],
  ["pyramid", "Add with the trade", "Adds to a winning trade each time it moves this many R further, keeping the whole basket's risk within the first trade's."],
  ["candles", "Stop behind recent candles", "Keeps the stop at the lowest low of the last this many candles (highest high for a sell). It only ever moves closer."],
  ["average", "Close past an average", "Closes the trade once a candle closes past the average of the last this many closes, in the trade's favour."],
  ["after", "Close after a number of candles", "Closes the trade at the close of this many candles after it opened, win or lose."],
];

/** One strategy in the lab: its line, and the seven-step builder behind Edit. */
export function StrategyEditor({ strategy, symbols, onChange, onRemove, onTest, onTradeHours, onSweepChoices, onSweep, startOpen = false, isNew = false, balance, currency = "" }: {
  strategy: Doc;
  symbols: string[];
  onChange: (s: Doc) => void;
  onRemove: () => void;
  /** Replays the saved strategy on recent candles, from this start balance: the engine's result. */
  onTest?: (money: BacktestMoney) => Promise<Doc>;
  /** The connected account's balance and currency, when known: a test starts from it. */
  balance?: number | null | undefined;
  currency?: string;
  /** "Trade only these hours": add a switched-off copy keeping these UK hours. */
  onTradeHours?: (mask: number[]) => void;
  /** "Try a range of settings": the settings on offer for this strategy as edited. */
  onSweepChoices?: ((strategy: Doc) => Promise<Json>) | undefined;
  /** Replays this strategy as edited over every pair of the two settings' values. */
  onSweep?: ((strategy: Doc, x: SweepChoice, y: SweepChoice, money: BacktestMoney) => Promise<Doc>) | undefined;
  startOpen?: boolean;
  isNew?: boolean;
}) {
  const s = strategy;
  const [step, setStep] = useState<number | null>(startOpen ? 1 : null);
  const [tested, setTested] = useState<Doc | string>("");
  const [testing, setTesting] = useState(false);
  // The start balance as typed; untouched, it follows the account's balance.
  const [typedStart, setTypedStart] = useState<string | null>(null);
  const [compounding, setCompounding] = useState(false);
  const opened = useRef<{ doc: Doc; json: string } | null>(startOpen ? { doc: strategy, json: JSON.stringify(strategy) } : null);
  // A strategy added just now goes away again on Cancel, until its first Done.
  const fresh = useRef(isNew);
  const uid = useRef(`strategy-${Math.random().toString(36).slice(2)}`).current;
  const tf = str(s.timeframe);
  function open() { opened.current = { doc: s, json: JSON.stringify(s) }; setTested(""); setStep(1); }
  function cancel() {
    const was = opened.current;
    setStep(null); opened.current = null;
    if (fresh.current) onRemove();
    else if (was && was.json !== JSON.stringify(s)) onChange(was.doc);
  }
  const nested = (key: string, field: string, value: Json) => onChange({ ...s, [key]: { ...obj(s[key]), [field]: value } });

  if (step === null) {
    return (
      <div className="trading-toolbar">
        <span className="trading-muted">{strategySummary(s)[0]}</span>
        <button type="button" onClick={open}>Edit</button>
        <button type="button" onClick={onRemove}>Remove strategy</button>
      </div>
    );
  }
  const problems = stepProblems(s, step);
  const startText = typedStart ?? String(startBalanceFor(balance));
  const startProblem = startBalanceProblem(startText);
  let body: ReactNode = null;
  if (step === 1) {
    const chosen = Array.isArray(s.symbols) ? s.symbols.filter((v): v is string => typeof v === "string") : [];
    body = <>
      <div className="trading-grid">
        <label>Name<input value={str(s.name)} onChange={(e) => onChange({ ...s, name: e.target.value })} /></label>
        <Select label="Timeframe" value={tf} options={TIMEFRAMES.map((t) => [t, t] as const)} onChange={(v) => onChange({ ...s, timeframe: v })} />
      </div>
      <div className="trading-toolbar" role="group" aria-label="Markets">
        {strategyMarkets(symbols, s).map((symbol) => (
          <label key={symbol}>
            <input type="checkbox" checked={chosen.includes(symbol)}
              onChange={(e) => onChange({ ...s, symbols: e.target.checked ? [...chosen, symbol] : chosen.filter((x) => x !== symbol) })} />
            {symbol}
          </label>
        ))}
      </div>
      <p className="trading-muted">Tick the markets it trades. It never trades one you have not ticked.</p>
    </>;
  } else if (step === 2) {
    const all = triggers(s);
    body = <>
      {all.map((entry, i) => (
        <fieldset key={i} className="trading-card">
          <legend>{i === 0 ? "Main trigger" : `Trigger ${i + 1}`} · {entryLabel(entry)}</legend>
          <TriggerFields entry={entry} main={i === 0} timeframe={str(s.timeframe)}
            symbols={Array.isArray(s.symbols) ? s.symbols.filter((v): v is string => typeof v === "string") : []}
            onChange={(e) => onChange(setTrigger(s, i, e))} />
          {i > 0 && <button type="button" onClick={() => onChange(removeTrigger(s, i))}>Remove trigger</button>}
        </fieldset>
      ))}
      <button type="button" disabled={all.length > MAX_ALSO} onClick={() => onChange(addTrigger(s))}>Add another trigger</button>
      {all.length > 1 && (
        <fieldset>
          <legend>With more than one trigger</legend>
          <label>
            <input type="radio" name={`${uid}-combine`} checked={combineMode(s) === "all"} onChange={() => onChange(setCombine(s, "all"))} /> All of these within{" "}
            <input type="number" aria-label="Candles" min={0} max={MAX_WITHIN_BARS} step="1" disabled={combineMode(s) !== "all"} value={num(s.within_bars)}
              onChange={(e) => onChange(setWithinBars(s, read(e.target.value)))} /> candles
          </label>
          <label>
            <input type="radio" name={`${uid}-combine`} checked={combineMode(s) === "any"} onChange={() => onChange(setCombine(s, "any"))} /> Any of these
          </label>
          <p className="trading-muted">0 or 1 candle means they all fire on the same candle.</p>
        </fieldset>
      )}
      <label>
        <input type="checkbox" checked={s.with_bias_only !== false} onChange={(e) => onChange({ ...s, with_bias_only: e.target.checked })} /> Follow market bias only
      </label>
    </>;
  } else if (step === 3) {
    const list = docs(s.confirmations);
    body = <>
      <p className="trading-muted">Every check must pass on the signal candle, or the trade is not taken.</p>
      {list.length === 0 && <p>No confirmations: the trigger alone decides.</p>}
      {list.map((c, i) => (
        <fieldset key={i} className="trading-card">
          <legend>{confirmationLabel(c, tf)}</legend>
          <ConfirmationFields c={c} strategy={s} timeframe={tf} onChange={(next) => onChange(updateConfirmation(s, i, next))} />
          <button type="button" onClick={() => onChange(removeConfirmation(s, i))}>Remove confirmation</button>
        </fieldset>
      ))}
      <button type="button" disabled={list.length >= MAX_CONFIRMATIONS} onClick={() => onChange(addConfirmation(s))}>Add confirmation</button>
      {!flowAllowed(s) && <p className="trading-muted">{FLOW_BITCOIN_ONLY}</p>}
    </>;
  } else if (step === 4) {
    const stop = obj(s.stop);
    const mode = str(stop.mode) || "last_swing";
    const target = obj(s.target);
    const choice = targetChoice(s);
    const stopField = (label: string, key: string, fallback: number, attrs: { min?: number; max?: number; step?: string } = {}) => (
      <NumberField label={label} min={attrs.min} max={attrs.max} step={attrs.step} value={num(stop[key], fallback)} onChange={(n) => onChange(setStopField(s, key, n))} />
    );
    const targetField = (label: string, key: string, fallback: number, max?: number) => (
      <NumberField label={label} max={max} value={num(target[key], fallback)} onChange={(n) => onChange(setTargetField(s, key, n))} />
    );
    const structural = mode === "swing" || mode === "level" || mode === "structure_break";
    body = <>
      <div className="trading-grid">
        <Select label="Stop" value={mode} options={STOP_MODES} onChange={(v) => onChange(chooseStop(s, v))} />
        {mode === "last_swing" && stopField("Pad beyond the candle (ATR)", "pad_atr", 0.25)}
        {mode === "atr" && stopField("Stop distance (ATR)", "multiple", 0)}
        {mode === "pips" && stopField("Stop distance (pips)", "pips", 0)}
        {structural && <>
          {stopField("Pad (ATR)", "pad_atr", 0.1, { max: 5 })}
          {stopField("Pad (pips)", "pad_pips", 0)}
          {mode !== "level" && stopField("Look back (candles)", "lookback", mode === "swing" ? 48 : 120, { min: 1, max: 1000, step: "1" })}
          {stopField("Shortest stop (ATR)", "min_stop_atr", 0.25, { max: 50 })}
          {stopField("Longest stop (ATR)", "max_stop_atr", 6, { max: 50 })}
        </>}
      </div>
      {mode === "level" && (
        <KindPicker label="Levels the stop may sit beyond" kinds={stop.kinds} fallback={["sr", "period", "session"]}
          onChange={(kinds) => onChange(setStopField(s, "kinds", kinds))} />
      )}
      <fieldset>
        <legend>Target</legend>
        <label>
          <input type="radio" name={`${uid}-target`} checked={choice === "r_multiple"} onChange={() => onChange(chooseTarget(s, "r_multiple"))} /> R multiple
        </label>
        <label>
          <input type="radio" name={`${uid}-target`} checked={choice === "next_level"} onChange={() => onChange(chooseTarget(s, "next_level"))} /> Next level (at least {num(target.min_r, 1)}R away)
        </label>
        {choice === "r_multiple"
          ? <div className="trading-grid">
              <NumberField label={target.mode === "r_multiple" ? "Target (times the risk)" : (ownAim(s) ? `Target (times the risk, 0 = ${ownAim(s)})` : "Target (times the risk)")} max={20} value={targetR(s)} onChange={(n) => onChange(setTargetR(s, n))} />
            </div>
          : <>
              <div className="trading-grid">
                {targetField("At least (R away)", "min_r", 1, 20)}
                {targetField("Short of the level by (ATR)", "buffer_atr", 0.1, 5)}
                {targetField("When no level qualifies (R)", "fallback_r", 0, 20)}
              </div>
              <p className="trading-muted">0 skips the trade; more places the target this many times the risk instead.</p>
              <KindPicker label="Levels the target may stop short of" kinds={target.kinds} fallback={["sr", "period", "session", "swing"]}
                onChange={(kinds) => onChange(setTargetField(s, "kinds", kinds))} />
            </>}
      </fieldset>
      {atStructure(s) && <p className="trading-muted">{STRUCTURE_NOTE}</p>}
    </>;
  } else if (step === 5) {
    const e = { ...EXIT_DEFAULTS, ...obj(s.exits) };
    const p = { ...PYRAMID_DEFAULTS, ...obj(e.pyramid) };
    const field = (label: string, key: string, max?: number) => (
      <NumberField label={label} max={max} value={num(e[key])} onChange={(n) => onChange(setExitField(s, key, n))} />
    );
    const candles = (label: string, key: string) => (
      <NumberField label={label} min={MIN_EXIT_CANDLES} max={MAX_EXIT_CANDLES} step="1" value={num(e[key])} onChange={(n) => onChange(setExitField(s, key, n))} />
    );
    body = <>
      <p className="trading-muted">{EXITS_NOTE} With none on, the account's rules manage its trades.</p>
      {EXIT_PARTS.map(([part, label, line]) => {
        const on = exitOn(s, part);
        return (
          <section key={part} className="trading-card">
            <label>
              <input type="checkbox" role="switch" checked={on} onChange={(ev) => onChange(toggleExit(s, part, ev.target.checked))} /> {label}
            </label>
            <p className="trading-muted">{line}</p>
            {on && part === "breakeven" && <div className="trading-grid">{field("At (R in profit)", "breakeven_r", 20)}{field("Lock in (R beyond the entry)", "lock_r")}</div>}
            {on && part === "trail" && <div className="trading-grid">{field("After (R in profit)", "trail_after_r", 20)}{field("Distance behind price (ATR)", "trail_atr", 20)}</div>}
            {on && part === "level" && <div className="trading-grid">{field("Only levels at least (R from the entry)", "level_min_r", 20)}{field("Short of the level by (ATR)", "level_buffer_atr", 5)}</div>}
            {on && part === "candles" && <div className="trading-grid">{candles("Behind the last (candles)", "trail_bars")}</div>}
            {on && part === "average" && <div className="trading-grid">{candles("Average of the last (candles)", "close_past_average")}</div>}
            {on && part === "after" && <div className="trading-grid">
              <NumberField label="Close after (candles)" min={MIN_EXIT_AFTER} max={MAX_EXIT_CANDLES} step="1" value={num(e.exit_after_bars)} onChange={(n) => onChange(setExitField(s, "exit_after_bars", n))} />
            </div>}
            {on && part === "pyramid" && (
              <div className="trading-grid">
                <NumberField label="Every (R)" max={20} value={num(p.step_r, 1)} onChange={(n) => onChange(setPyramidField(s, "step_r", n))} />
                <NumberField label="Up to (adds)" min={1} max={10} step="1" value={num(p.max_adds, 2)} onChange={(n) => onChange(setPyramidField(s, "max_adds", n))} />
                <label>
                  <input type="checkbox" checked={typeof p.lock_r === "number"} onChange={(ev) => onChange(setPyramidField(s, "lock_r", ev.target.checked ? 0 : null))} /> Lock profit on every add
                </label>
                {typeof p.lock_r === "number"
                  ? <NumberField label="Keep at least (R, 0 = break-even)" max={10} value={num(p.lock_r, 0)} onChange={(n) => onChange(setPyramidField(s, "lock_r", n))} />
                  : <label>
                      <input type="checkbox" checked={p.require_protected !== false} onChange={(ev) => onChange(setPyramidField(s, "require_protected", ev.target.checked))} /> Only after break-even
                    </label>}
              </div>
            )}
          </section>
        );
      })}
    </>;
  } else if (step === 6) {
    const session = obj(s.session);
    const days = Array.isArray(session.days) ? session.days : [true, true, true, true, true, false, false];
    body = <>
      <div className="trading-grid">
        <NumberField label="Session start (broker minute)" max={1440} step="1" value={num(session.start_minute)} onChange={(n) => nested("session", "start_minute", n)} />
        <NumberField label="Session end (broker minute)" max={1440} step="1" value={num(session.end_minute)} onChange={(n) => nested("session", "end_minute", n)} />
        <NumberField label="Risk percent" max={100} value={num(s.risk_pct)} onChange={(n) => onChange({ ...s, risk_pct: n })} />
        <NumberField label="Maximum positions" min={1} step="1" value={num(s.max_positions)} onChange={(n) => onChange({ ...s, max_positions: n })} />
        <NumberField label="Cooldown bars" step="1" value={num(s.cooldown_bars)} onChange={(n) => onChange({ ...s, cooldown_bars: n })} />
        <NumberField label="Daily loss stop" value={num(s.daily_loss_stop)} onChange={(n) => onChange({ ...s, daily_loss_stop: n })} />
      </div>
      <p className="trading-muted">The same start and end minute means all day.</p>
      <details className="trading-card">
        <summary>More options{guardsChanged(s) > 0 ? ` · ${guardsChanged(s)} changed` : ""}</summary>
        <label>
          <input type="checkbox" role="switch" checked={s.rollover_guard === true} onChange={(ev) => onChange(setGuardField(s, "rollover_guard", ev.target.checked))} /> Skip the daily rollover
        </label>
        <p className="trading-muted">{ROLLOVER_LINE}</p>
        <div className="trading-grid">
          {GUARD_FIELDS.map((f) => (
            <div key={f.key}>
              <NumberField label={f.label} min={0} max={f.max} step={String(f.step)} value={num(s[f.key], 0)} onChange={(n) => onChange(setGuardField(s, f.key, n))} />
              <p className="trading-muted">{f.line}</p>
            </div>
          ))}
        </div>
      </details>
      <div className="trading-toolbar" role="group" aria-label="Days">
        {["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map((d, i) => (
          <label key={d}>
            <input type="checkbox" checked={days[i] === true}
              onChange={(e) => nested("session", "days", days.map((v, j) => (j === i ? e.target.checked : v)))} />
            {d}
          </label>
        ))}
      </div>
    </>;
  } else {
    body = <>
      <ul className="strategy-summary">{strategySummary(s).map((line, i) => <li key={i}>{line}</li>)}</ul>
      {onTest && <>
        <div className="trading-grid">
          <label>
            {currency ? `Start balance (${currency})` : "Start balance"}
            <input inputMode="decimal" value={startText} onChange={(e) => { setTypedStart(e.target.value); setTested(""); }} />
          </label>
          <label>
            <input type="checkbox" role="switch" checked={compounding} onChange={(e) => { setCompounding(e.target.checked); setTested(""); }} /> Compounding
          </label>
        </div>
        <p className="trading-muted">{startProblem ?? "Your account's balance when connected, else 10,000."}{" "}
          {compounding
            ? "Each trade risks its share of the balance at the time, so wins and losses grow or shrink the next trade."
            : "Off: every trade risks its share of the start balance."}</p>
        <button type="button" disabled={testing || startProblem !== null} onClick={() => {
          const start = parseStartBalance(startText);
          if (start === null) return;
          setTesting(true);
          void onTest({ start_balance: start, compounding }).then((r) => setTested(r), (error: unknown) => setTested(error instanceof Error ? error.message : "The test did not finish.")).finally(() => setTesting(false));
        }}>{testing ? "Testing…" : "Test on recent candles"}</button>
        <p className="trading-muted">Replays the saved version on the last 1,500 candles; save first to test changes.</p>
        {typeof tested === "string"
          ? tested && <p role="status">{tested}</p>
          : <BacktestResult result={tested} onTradeHours={onTradeHours} onOpenTrade={(trade) => {
              const sym = str(trade.symbol) || str(s.symbol) || (Array.isArray(s.symbols) && typeof s.symbols[0] === "string" ? s.symbols[0] : "");
              if (sym && typeof window !== "undefined") {
                window.location.assign(`/chart?symbol=${encodeURIComponent(sym)}`);
              }
            }} />}
      </>}
      {onSweepChoices && onSweep && <SweepPanel key={str(obj(s.entry).kind)}
        loadChoices={() => onSweepChoices(s)}
        run={(x, y) => onSweep(s, x, y, { start_balance: parseStartBalance(startText) ?? startBalanceFor(balance), compounding })} />}
      <RunModeChoice strategy={s} onChange={onChange} name={`${uid}-mode`} />
      <p className="trading-muted">Save strategies keeps these changes.</p>
    </>;
  }
  return (
    <section className="strategy-builder" aria-label={`Edit ${str(s.name) || "strategy"}`}>
      <div className="trading-toolbar">
        <span>Step {step} of {STEPS.length}</span>
        <b>{STEPS[step - 1]}</b>
        <button type="button" onClick={cancel}>✕ Cancel</button>
      </div>
      {body}
      {problems.length > 0 && <ul role="alert" className="strategy-problems">{problems.map((p) => <li key={p}>{p}</li>)}</ul>}
      <div className="trading-toolbar">
        <button type="button" disabled={step === 1} onClick={() => setStep(step - 1)}>Back</button>
        {step < STEPS.length
          ? <button type="button" disabled={problems.length > 0} onClick={() => setStep(step + 1)}>Next</button>
          : <button type="button" disabled={problems.length > 0} onClick={() => { setStep(null); opened.current = null; fresh.current = false; }}>Done</button>}
      </div>
    </section>
  );
}
