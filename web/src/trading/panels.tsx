import { useEffect, useRef, useState, type FormEvent } from "react";
import {RiskControls, riskPatch, validateRiskSettings, type RiskField} from './risk-controls';
import { TradingPerformance } from "./performance";
import { PortfolioResearch } from "./research";
import { ModularAnalyticsAndScannerPanel } from "./ModularDeskPanels";
import {
  ChannelRulesEditor,
  StrategyEditor,
  RecommendedChannels,
} from "./advanced";
import { RunModeChoice } from "./strategy-stepper";
import { GroupResult, hoursCopy } from "./backtest-result";
import { backtestBody, liveFlowLine, startBalanceFor } from "./strategy-builder";
import { hasCopies, splitFrom, strategiesPayload, strategyOrder, sweepBody, withCopies } from "./strategy-sessions";
import { array } from "../api/decode";
import { friendlyError, Problem } from "../api/http";
import { useApp } from "../app/context";
import type { Me } from "../api/types";
import { signalHistoryVisible } from "./history";
import {
  Trading,
  jsonObjectDecoder,
  jsonDecoder,
  stateDecoder,
  type Json,
} from "../api/trading";

type Document = { [key: string]: Json };
function record(value: Json | undefined): Document {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? value
    : {};
}
function list(value: Json | undefined): Document[] {
  return Array.isArray(value) ? value.map(record) : [];
}
function text(value: Json | undefined) {
  return typeof value === "string" || typeof value === "number"
    ? String(value)
    : "";
}
type Props = { api: Trading; ready: boolean; report: (e: unknown) => void };

/** A part only the apps have reads as none here; any other failure is one. */
function notHere(e: unknown): null {
  if (e instanceof Problem) return null;
  throw e;
}

export function TradingSignals({ api, ready, report }: Props) {
  const { hub, user } = useApp();
  const [historyAccess, setHistoryAccess] = useState<Me | null>(null);
  const [signals, setSignals] = useState<Document>({}),
    [settings, setSettings] = useState<Document>({}),
    [history, setHistory] = useState<Document[]>([]),
    [here, setHere] = useState<boolean | null>(null),
    [busy, setBusy] = useState(false);
  async function load() {
    setHistoryAccess(null);
    const [s, c, h, access] = await Promise.all([
      // Only the apps keep the waiting signals of a login held by the browser; the channel settings still work.
      api.core("/signals", jsonObjectDecoder).catch(notHere),
      api.core("/settings", jsonObjectDecoder),
      api.core("/signals/history", array(jsonObjectDecoder)).catch(notHere),
      hub.me().catch(() => null),
    ]);
    setHere(s !== null);
    setSignals(s ?? {});
    setSettings(c);
    setHistory(h ?? []);
    setHistoryAccess(access);
  }
  useEffect(() => {
    void load().catch(report);
    const timer = setInterval(() => void load().catch(report), 10000);
    return () => clearInterval(timer);
  }, [api, hub, user?.id, user?.tenant_id, report]);
  async function decide(id: string, approve: boolean) {
    setBusy(true);
    try {
      await api.core(
        `/signals/${encodeURIComponent(id)}/${approve ? "approve" : "reject"}`,
        jsonDecoder,
        "POST",
        {},
      );
      await load();
    } catch (e) {
      report(e);
    } finally {
      setBusy(false);
    }
  }
  async function mode(id: Json | undefined, value: string) {
    try {
      const live = await api.core("/settings", jsonObjectDecoder);
      await api.core("/settings", jsonObjectDecoder, "PUT", {
        ...live,
        signal_channels: list(live.signal_channels).map((c) =>
          c.id === id ? { ...c, mode: value } : c,
        ),
      });
      await load();
    } catch (e) {
      report(e);
    }
  }
  return (
    <section>
      {here && <TradingPerformance api={api} ready={ready} report={report} />}
      {here && <ModularAnalyticsAndScannerPanel api={api} report={report} />}
      {here === false && (
        <p className="notice">Signals are placed by the phone or computer app that trades this account, so they wait there for your answer. What you set here reaches it.</p>
      )}
      {here && <h2>Waiting signals</h2>}
      {here && list(signals.pending).length === 0 && (
        <p>No signals waiting for approval.</p>
      )}
      {list(signals.pending).map((p) => (
        <article key={text(p.id)} className="trading-card">
          <b>{text(p.channel)}</b>
          <p>
            {text(p.summary) ||
              `${text(record(p.plan).symbol)} ${text(record(p.plan).side)}`}
          </p>
          <p>Risk {text(record(p.plan).risk_cash)}</p>
          <button
            disabled={!ready || busy}
            onClick={() => void decide(text(p.id), true)}
          >
            Place signal
          </button>{" "}
          <button
            disabled={!ready || busy}
            onClick={() => void decide(text(p.id), false)}
          >
            Decline
          </button>
        </article>
      ))}
      <h2>Channel modes</h2>
      <RecommendedChannels
        api={api}
        ready={ready}
        report={report}
        onSaved={load}
      />
      {list(settings.signal_channels).map((c) => (
        <label key={text(c.id)} className="trading-card">
          {text(c.name)}
          <select
            disabled={!ready}
            value={text(c.mode)}
            onChange={(e) => void mode(c.id, e.target.value)}
          >
            <option value="off">Off</option>
            <option value="notify">Ask me</option>
            <option value="auto">Auto</option>
          </select>
        </label>
      ))}
      <h2>Channel trading rules</h2>
      {list(settings.signal_channels).map((c) => (
        <ChannelRulesEditor
          key={text(c.id)}
          api={api}
          channel={c}
          ready={ready}
          report={report}
          onSaved={load}
        />
      ))}
      {here && <h2>Signal history</h2>}
      {history.filter((h) => signalHistoryVisible(h, user, historyAccess)).slice(0, 100).map((h, i) => (
        <article key={`${text(h.id)}:${i}`} className="trading-card">
          <b>{text(record(h.message).channel) || text(h.channel)}</b>
          {record(h.message).source == null && <p className="muted small">Legacy source unknown</p>}
          <p>{text(record(h.message).text) || text(h.text) || text(h.summary)}</p>
          <p>
            {text(record(h.result).summary) ||
              text(record(h.result).reason) ||
              text(record(h.result).outcome)}
          </p>
        </article>
      ))}
    </section>
  );
}

export function TradingSettings({
  api,
  strategies,
  ready,
  report,
}: Props & { strategies: boolean }) {
  const [settings, setSettings] = useState<Document>({}),
    [dirty, setDirty] = useState(false),
    [busy, setBusy] = useState(false),
    [note, setNote] = useState(""),
    [added, setAdded] = useState(""),
    [account, setAccount] = useState<{ balance: number; currency: string } | null>(null),
    [flowLines, setFlowLines] = useState<Record<string, string>>({});
  const riskEdits = useRef(new Map<RiskField, Json>());
  const saving = useRef(false);
  useEffect(() => {
    void api
      .core("/settings", jsonObjectDecoder)
      .then((s) => {
        setSettings(s);
        riskEdits.current.clear();
        setDirty(false);
      })
      .catch(report);
  }, [api, report]);
  // A strategy test starts from the connected account's balance; with no account, from 10,000.
  useEffect(() => {
    if (!strategies) return;
    let live = true;
    void api.core("/state", stateDecoder)
      .then((st) => { if (live) setAccount({ balance: st.balance, currency: st.currency }); })
      .catch(() => { if (live) setAccount(null); });
    return () => { live = false; };
  }, [api, strategies]);
  // The engine's live order-flow notices: switched off, back, or waiting. Refreshed with each save.
  useEffect(() => {
    if (!strategies) return;
    let live = true;
    void api.core("/strategies/stats?days=1", jsonDecoder)
      .then((rows) => {
        if (!live || !Array.isArray(rows)) return;
        const out: Record<string, string> = {};
        for (const r of rows) {
          if (typeof r !== "object" || r === null || Array.isArray(r)) continue;
          const line = liveFlowLine(r);
          if (line && typeof r.id === "string") out[r.id] = line;
        }
        setFlowLines(out);
      })
      .catch(() => { if (live) setFlowLines({}); });
    return () => { live = false; };
  }, [api, strategies, dirty]);
  function update(key: string, value: Json) {
    setSettings((s) => ({ ...s, [key]: value }));
    setDirty(true);
  }
  function updateRisk(field: RiskField, value: Json) {
    riskEdits.current.set(field, value);
    setSettings(current => riskPatch(current, field, value));
    setDirty(true); setNote('');
  }
  function strategy(index: number, edited: Document) {
    update(
      "strategies",
      list(settings.strategies).map((s, i) => (i === index ? edited : s)),
    );
  }
  async function save(e: FormEvent) {
    e.preventDefault();
    if (!ready || saving.current || !dirty) return;
    saving.current = true;
    setBusy(true);
    try {
      const live = await api.core("/settings", jsonObjectDecoder);
      const payload = strategies
        ? strategiesPayload(live, settings)
        : [...riskEdits.current].reduce((current, [field, value]) => riskPatch(current, field, value), live);
      if (!strategies) validateRiskSettings(payload);
      const saved = await api.core(
        "/settings",
        jsonObjectDecoder,
        "PUT",
        payload,
      );
      setSettings(saved);
      riskEdits.current.clear();
      setDirty(false);
      setNote("Saved.");
    } catch (e) {
      report(e);
    } finally {
      saving.current = false;
      setBusy(false);
    }
  }
  return (
    <form onSubmit={save}>
      <h2>{strategies ? "Strategies" : "Risk settings"}</h2>
      {strategies && <PortfolioResearch api={api} report={report} />}
      {strategies ? (
        <>
          {strategyOrder(list(settings.strategies)).map(({ index: i, copy }) => { const s = list(settings.strategies)[i] ?? {}; return (
            <fieldset key={text(s.id)} className={copy ? "trading-card strategy-copy" : "trading-card"}>
              <legend>{text(s.name) || text(s.id)}</legend>
              {flowLines[text(s.id)] && <p role="status" data-testid={`strategy-notice-${text(s.id)}`}>{flowLines[text(s.id)]}</p>}
              <RunModeChoice
                strategy={s}
                name={`mode-${text(s.id)}`}
                onChange={(edited) => strategy(i, edited)}
              />
              <StrategyEditor
                key={text(s.id)}
                strategy={s}
                startOpen={text(s.id) === added}
                isNew={text(s.id) === added}
                symbols={
                  Array.isArray(settings.symbols)
                    ? settings.symbols.filter(
                        (v): v is string => typeof v === "string",
                      )
                    : []
                }
                onChange={(edited) => strategy(i, edited)}
                onRemove={() => {
                  if (text(s.id) === added) setAdded("");
                  update(
                    "strategies",
                    list(settings.strategies).filter((_, j) => j !== i),
                  );
                }}
                balance={account?.balance}
                currency={account?.currency ?? ""}
                onTest={(money) =>
                  api.core(
                    `/strategies/${encodeURIComponent(text(s.id))}/backtest?bars=1500`,
                    jsonObjectDecoder,
                    "POST",
                    backtestBody(money),
                  )
                }
                onTradeHours={(mask) => {
                  const id = "s" + crypto.randomUUID().replace(/-/g, "").slice(0, 6);
                  update("strategies", [...list(settings.strategies), hoursCopy(s, mask, id)]);
                  setNote("Added a copy that trades only these hours. It is off: save strategies, then test it before you turn it on.");
                }}
                onSweepChoices={(edited) => api.core("/strategies/sweep/choices", jsonDecoder, "POST", { strategy: edited, symbol: firstSymbol(edited) })}
                onSweep={(edited, x, y, money) => api.core("/strategies/sweep", jsonObjectDecoder, "POST", sweepBody(edited, firstSymbol(edited), x, y, backtestBody(money)))}
              />
              <SessionTools
                api={api}
                strategy={s}
                all={list(settings.strategies)}
                unsaved={dirty}
                startBalance={startBalanceFor(account?.balance)}
                onCopies={(copies) => setSettings((current) => ({ ...current, strategies: withCopies(list(current.strategies), copies) }))}
              />
            </fieldset>
          ); })}
          <button
            type="button"
            onClick={() => {
              const id = crypto.randomUUID();
              setAdded(id);
              update("strategies", [
                ...list(settings.strategies),
                {
                  id,
                  name: "New strategy",
                  enabled: false,
                  symbols: settings.symbols ?? [],
                  timeframe: "M15",
                  entry: { kind: "structure_break", kinds: ["bos", "choch"] },
                  with_bias_only: true,
                  risk_pct: 0.5,
                  stop: { mode: "last_swing", pad_atr: 0.25 },
                  tp_r: 2,
                  session: {
                    start_minute: 0,
                    end_minute: 0,
                    days: [true, true, true, true, true, false, false],
                  },
                  max_positions: 1,
                  cooldown_bars: 3,
                  daily_loss_stop: 0,
                },
              ]);
            }}
          >
            Add strategy
          </button>
          {list(settings.strategies).length === 0 && (
            <p>No strategies are configured for this account.</p>
          )}
        </>
      ) : (
        <>
          <RiskControls settings={settings} disabled={!ready || busy} onChange={updateRisk} />
        </>
      )}
      {note && <p role="status">{note}</p>}
      <button disabled={!ready || !dirty || busy}>
        Save {strategies ? "strategies" : "protections"}
      </button>
    </form>
  );
}

/** The market a sweep runs on: the strategy's first. */
function firstSymbol(strategy: Document): string {
  return Array.isArray(strategy.symbols) ? text(strategy.symbols[0]) : "";
}

/**
 * "Split by session" for an original, and "Test the sessions together" once
 * it has copies (or on a copy). Both read the saved strategies, so they wait
 * for unsaved changes to be saved.
 */
function SessionTools({ api, strategy, all, unsaved, startBalance, onCopies }: {
  api: Trading;
  strategy: Document;
  all: Document[];
  unsaved: boolean;
  startBalance: number;
  onCopies: (copies: Document[]) => void;
}) {
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notes, setNotes] = useState<string[]>([]);
  const [problem, setProblem] = useState("");
  const [group, setGroup] = useState<Document | null>(null);
  const id = text(strategy.id);
  const copy = splitFrom(strategy) !== "";
  const split = !copy && !hasCopies(strategy, all);
  const together = copy || hasCopies(strategy, all);
  if (!split && !together && notes.length === 0) return null;
  const names = (key: string) => text(all.find((s) => text(s.id) === key)?.name) || key;
  const failed = (e: unknown) => setProblem(friendlyError(e));
  async function doSplit() {
    setBusy(true); setProblem("");
    try {
      const reply = await api.core(`/strategies/${encodeURIComponent(id)}/split`, jsonObjectDecoder, "POST");
      onCopies(list(reply.copies));
      setNotes(Array.isArray(reply.notes) ? reply.notes.map(text).filter((n) => n !== "") : []);
      setAsking(false);
    } catch (e) { failed(e); } finally { setBusy(false); }
  }
  async function doGroup() {
    setBusy(true); setProblem(""); setGroup(null);
    try {
      setGroup(await api.core(`/strategies/${encodeURIComponent(id)}/group_backtest?symbol=${encodeURIComponent(firstSymbol(strategy))}&bars=1500`,
        jsonObjectDecoder, "POST", backtestBody({ start_balance: startBalance, compounding: false })));
    } catch (e) { failed(e); } finally { setBusy(false); }
  }
  return (
    <div className="strategy-sessions">
      {split && (asking
        ? <div role="group" aria-label="Split by session">
            <p>Make one copy for each session this strategy trades in. Each copy starts off, and you can change its hours, stop, target and risk.</p>
            <button type="button" disabled={busy} onClick={() => void doSplit()}>{busy ? "Splitting…" : "Split into session copies"}</button>{" "}
            <button type="button" disabled={busy} onClick={() => setAsking(false)}>Keep it as it is</button>
          </div>
        : <button type="button" disabled={unsaved} onClick={() => { setAsking(true); setProblem(""); }}>Split by session</button>)}
      {together && <button type="button" disabled={busy || unsaved} onClick={() => void doGroup()}>{busy ? "Testing…" : "Test the sessions together"}</button>}
      {unsaved && (split || together) && <p className="trading-muted">Save strategies first: these use the saved version.</p>}
      {notes.length > 0 && <ul role="status">{notes.map((n, i) => <li key={i}>{n}</li>)}</ul>}
      {problem && <p role="alert">{problem}</p>}
      {group && <GroupResult group={group} names={names} />}
    </div>
  );
}

export { BrokerChart as TradingChart } from "./chart";
