// Order flow on the chart page: the heatmap chart with bubbles, marks and
// the delta pane, the depth ladder, and footprint, profile, tape, replay and
// settings below. Shown only when the brand's `orderflow` switch is on.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import type { Decoder } from "../api/decode";
import { useSwitch } from "../app/context";
import { alignmentLabel } from "./align";
import { fetchInfo, type Call, type OrderflowSymbol } from "./api";
import { directionColours } from "./colour";
import { OrderflowFeed, type ChartMid } from "./feed";
import type { LadderOrder } from "./ladder";
import { brokerSymbolFor, type TradeGate } from "./ladder";
import { CertificationForm } from "./Certification";
import { OrderflowChart } from "./OrderflowChart";
import { Ladder, SettingsPanel, StatusChip, Tape, useThrottledTick } from "./panels";
import type { Replay } from "./replay";
import { loadSettings, saveSettings, type OrderflowSettings } from "./settings";
import { FootprintPanel, ProfilePanel, ReplayPanel } from "./study-panels";
import { priceDecimals, refusalWords } from "./words";
import { GOLD_SYM, goldLiveLine, useGoldSource } from "./gold/use-gold";
import { CME_MARKETS, marketFor } from "./gold/markets";
import { GoldDataPanel, goldStateWords } from "./gold/GoldDataPanel";
import type { GoldRunner } from "./gold/runner";
import "./orderflow.css";

/** What the view needs from the hub. */
export interface OrderflowHub {
  session: { accessToken(): Promise<string> };
  call<T>(path: string, decoder: Decoder<T>, opts?: { method?: "GET" | "PUT"; body?: unknown }): Promise<T>;
}

/** A connected trading account, for alignment and ladder orders. */
export interface OrderflowTrading {
  /** "#4411203 on Vantage-Demo", for the ladder's words. */
  account: string;
  symbols: readonly string[];
  spec(symbol: string): { tick_size: number; digits: number } | null;
  quote(symbol: string): { bid: number; ask: number; time_ms: number } | null;
  /** Open the order ticket with this limit order prefilled. */
  onOrder(order: LadderOrder): void;
  /** Ask the engine to keep streaming this market's quote (it adds to what it streams). */
  watch?(symbol: string): void;
}

export interface OrderflowViewProps {
  hub: OrderflowHub;
  userId: number | string | null;
  dark: boolean;
  trading?: OrderflowTrading | null;
  /** The chart's price when no account is connected (last candle close). */
  chartMid?: ChartMid;
  /** The same, per market; preferred over `chartMid` when given. */
  chartMidFor?: (sym: string) => ReturnType<ChartMid>;
  /** For tests: the page's gold runner. */
  goldRunner?: GoldRunner;
}

const TABS = ["Footprint", "Profile", "Tape", "Replay", "Settings"] as const;
type Tab = (typeof TABS)[number];

/** The switch check, so pages can drop it in unconditionally. */
export function OrderflowSection(props: OrderflowViewProps) {
  const on = useSwitch("orderflow");
  if (!on) return null;
  return <OrderflowView {...props} />;
}

export function OrderflowView({ hub, userId, dark, trading = null, chartMid, chartMidFor, goldRunner }: OrderflowViewProps) {
  const call: Call = useCallback((p, d, o) => hub.call(p, d, o), [hub]);
  const [settings, setSettingsState] = useState<OrderflowSettings>(() => loadSettings(userId));
  useEffect(() => { setSettingsState(loadSettings(userId)); }, [userId]);
  const setSettings = useCallback((s: OrderflowSettings) => { setSettingsState(s); saveSettings(userId, s); }, [userId]);
  const [symbols, setSymbols] = useState<OrderflowSymbol[] | null>(null);
  const [infoNote, setInfoNote] = useState("");
  /** The brand's gold feed is offered but this member has not answered the questions yet. */
  const [goldOffer, setGoldOffer] = useState(false);
  /** The brand offers its own licensed gold feed at all. */
  const [brandGold, setBrandGold] = useState(false);
  const [askGold, setAskGold] = useState(false);
  const [infoRev, setInfoRev] = useState(0);
  const [sym, setSym] = useState("BTCUSD");
  const [tab, setTab] = useState<Tab>("Footprint");
  const [replay, setReplay] = useState<Replay | null>(null);
  const [visible, setVisible] = useState<{ from: number; to: number } | null>(null);
  const [devPoc, setDevPoc] = useState<[number, number][] | null>(null);

  useEffect(() => {
    let live = true;
    fetchInfo(call).then((info) => {
      if (!live) return;
      setSymbols(info.symbols);
      const first = info.symbols[0]?.sym;
      if (first && !marketFor(sym) && !info.symbols.some((s) => s.sym === sym)) setSym(first);
      setBrandGold(info.brand_gold.offered);
      setInfoNote(info.enabled ? "" : "Order flow is switched off for this brand.");
      setGoldOffer(info.brand_gold.offered && !info.brand_gold.certified);
    }).catch(() => {
      // A hub without this endpoint yet: try the stream anyway; it refuses if it cannot.
      if (live) setSymbols([]);
    });
    return () => { live = false; };
  }, [call, infoRev]);

  const brokerSym = trading ? brokerSymbolFor(sym, trading.symbols) : null;
  const tradingRef = useRef(trading);
  tradingRef.current = trading;
  // The engine streams a market only while a chart asks for it every minute.
  useEffect(() => {
    if (!brokerSym) return;
    const ask = () => tradingRef.current?.watch?.(brokerSym);
    ask();
    const timer = setInterval(ask, 10_000);
    return () => clearInterval(timer);
  }, [brokerSym]);
  const chartMidRef = useRef(chartMid);
  chartMidRef.current = chartMid;
  const chartMidForRef = useRef(chartMidFor);
  chartMidForRef.current = chartMidFor;
  const midSource: ChartMid = useCallback(() => {
    const t = tradingRef.current;
    if (t) {
      const bs = brokerSymbolFor(sym, t.symbols);
      const q = bs ? t.quote(bs) : null;
      return q && q.bid > 0 && q.ask > 0 ? { mid: (q.bid + q.ask) / 2, ageMs: Math.max(0, Date.now() - q.time_ms) } : null;
    }
    const per = chartMidForRef.current;
    return per ? per(sym) : chartMidRef.current?.() ?? null;
  }, [sym]);
  const gold = useGoldSource({ userId, sym, brandOffered: brandGold, runner: goldRunner, chartMid: midSource });
  const ownGold = gold.ownGold;

  const feed = useMemo(
    () => new OrderflowFeed({ token: () => hub.session.accessToken(), call }, { sym, venues: settings.venues, res: settings.heatRes }, midSource),
    // One feed per hub; symbol and venue changes go through update().
    [hub],
  );
  // The member's own gold data never touches the hub: no hub stream while it shows.
  useEffect(() => {
    if (ownGold) return;
    feed.start();
    return () => feed.stop();
  }, [feed, ownGold]);
  useEffect(() => { feed.update({ sym, venues: settings.venues, res: settings.heatRes }); }, [feed, sym, settings.venues, settings.heatRes]);
  useEffect(() => { feed.setChartMid(midSource); }, [feed, midSource]);

  // Replay draws from its own store; the views redraw when it advances.
  const replayListeners = useRef(new Set<() => void>());
  const onReplayAdvance = useCallback(() => { for (const fn of replayListeners.current) fn(); }, []);
  const onReplayChange = useCallback((fn: () => void) => { replayListeners.current.add(fn); return () => { replayListeners.current.delete(fn); }; }, []);
  const live = ownGold ? gold.runner : feed;
  const onFeedChange = useCallback((fn: () => void) => live.onChange(fn), [live]);
  const onChange = replay ? onReplayChange : onFeedChange;
  const store = replay ? replay.store : live.store;
  const tick = useThrottledTick(onChange, 250);
  const slowTick = useThrottledTick(onChange, 2000);

  const colours = useMemo(() => directionColours(dark, settings.colourBlind), [dark, settings.colourBlind]);
  const now = Date.now();
  const offset = live.offset();
  // One render can fall between choosing a market and the runner clearing the last one.
  const wrongMarket = ownGold && gold.runner.market.sym !== gold.market?.sym;
  const meta = wrongMarket ? null : store.meta ?? live.store.meta;
  const spec = trading && brokerSym ? trading.spec(brokerSym) : null;
  const quote = trading && brokerSym ? trading.quote(brokerSym) : null;
  const decimals = spec ? spec.digits : meta ? (ownGold && sym !== GOLD_SYM ? Math.max(1, priceDecimals(store.dom?.tick ?? 1, meta.pd)) : offset !== null && offset !== 0 ? 2 : priceDecimals(store.dom?.tick ?? 100, meta.pd)) : 2;
  const venuesLive = (live.store.status?.venues ?? []).some((v) => v.state === "live" && (ownGold || settings.venues.includes(v.id)));
  const gate: TradeGate = {
    connected: !!trading && !!brokerSym && !!spec,
    aligned: live.aligner.ready(now),
    quoteAgeMs: quote ? Math.max(0, now - quote.time_ms) : null,
    venuesLive,
    replaying: !!replay,
  };
  void tick;

  const goldPanel = gold.market ? (
    <GoldDataPanel userId={userId} runner={gold.runner} brandOffered={brandGold} source={gold.source} market={gold.market} onSource={(s) => { setReplay(null); gold.setSource(s); }} liveLine={goldLiveLine(gold, !!feed.store.meta, now)} />
  ) : null;
  const marketPicker = (
    <label className="inline-field">
      <span>Market</span>
      <select value={sym} onChange={(e) => { setReplay(null); setSym(e.target.value); }}>
        {[...new Set([...(symbols ?? []).map((s) => s.sym), ...CME_MARKETS.map((m) => m.sym)])].map((s) => { const m = marketFor(s); return <option key={s} value={s}>{m ? `${s} (${m.name})` : s}</option>; })}
      </select>
    </label>
  );

  if (feed.refused && !ownGold) {
    return (
      <section className="card of-root" aria-labelledby="of-title">
        <div className="of-head">
          <h2 id="of-title" className="card-title">Order flow</h2>
          {marketPicker}
        </div>
        {feed.refused === "certify" ? (
          <CertificationForm call={call} onCertified={() => feed.restart()} />
        ) : (
          <p role="status">{refusalWords(feed.refused)}</p>
        )}
        {goldPanel}
      </section>
    );
  }
  const streamWords = ownGold
    ? (gold.runner.state.kind === "live" ? "" : gold.runner.running || gold.runner.state.kind !== "stopped" ? goldStateWords(gold.runner.state) : "")
    : feed.state.kind === "retrying" ? `Reconnecting order flow in ${Math.ceil(feed.state.inMs / 1000)} s…` : feed.state.kind === "connecting" && !meta ? "Connecting order flow…" : "";
  const tabs = ownGold ? TABS.filter((t) => t !== "Replay") : TABS;
  return (
    <section className="card of-root" aria-labelledby="of-title">
      <div className="of-head">
        <h2 id="of-title" className="card-title">Order flow</h2>
        {marketPicker}
      </div>
      <StatusChip meta={meta} status={live.store.status} venues={ownGold ? [0] : settings.venues} live={live.store.live} alignment={alignmentLabel(meta?.source ?? "", offset, meta?.pd)} />
      {gold.market && <p className="of-muted">{goldLiveLine(gold, !!feed.store.meta, now)}</p>}
      {infoNote && <p className="of-muted">{infoNote}</p>}
      {goldOffer && !askGold && (
        <p className="of-muted">
          Gold order flow is available from your brand.{" "}
          <button type="button" className="button" onClick={() => setAskGold(true)}>Answer a few questions to turn it on</button>
        </p>
      )}
      {goldOffer && askGold && <CertificationForm call={call} onCertified={() => { setAskGold(false); setGoldOffer(false); setInfoRev((r) => r + 1); }} />}
      {streamWords && <p className="of-muted" role="status">{streamWords}</p>}
      {replay && <p className="of-caution" role="status">▲ Replay: showing the past. Live order flow carries on underneath.</p>}
      {meta ? (
        <>
          <div className="of-main">
            <OrderflowChart
              store={store}
              onChange={onChange}
              offset={offset ?? 0}
              decimals={decimals}
              settings={settings}
              colours={colours}
              dark={dark}
              devPoc={tab === "Profile" ? devPoc : null}
              onVisible={setVisible}
            />
            <Ladder
              store={store}
              meta={meta}
              offset={offset ?? 0}
              decimals={decimals}
              settings={settings}
              gate={gate}
              order={trading && brokerSym && spec && quote ? { account: trading.account, symbol: brokerSym, spec, quote, send: trading.onOrder } : null}
            />
          </div>
          <div className="segmented of-tabs" role="tablist" aria-label="Order-flow views">
            {tabs.map((t) => (
              <button key={t} type="button" role="tab" aria-selected={tab === t} onClick={() => setTab(t)}>
                {tab === t ? "✓ " : ""}{t === "Tape" ? "Smart tape" : t === "Replay" ? (replay ? "Replay (on)" : "Replay") : t}
              </button>
            ))}
          </div>
          <div role="tabpanel">
            {tab === "Footprint" && <FootprintPanel store={store} meta={meta} offset={offset ?? 0} decimals={decimals} settings={settings} onSettings={setSettings} colours={colours} tick={slowTick} />}
            {tab === "Profile" && <ProfilePanel store={store} meta={meta} offset={offset ?? 0} decimals={decimals} settings={settings} onSettings={setSettings} colours={colours} visible={visible} tick={slowTick} onDevPoc={setDevPoc} />}
            {tab === "Tape" && <Tape store={store} meta={meta} offset={offset ?? 0} decimals={decimals} settings={settings} onSettings={setSettings} />}
            {tab === "Replay" && !ownGold && <ReplayPanel call={call} meta={meta} venues={settings.venues} settings={settings} replay={replay} onReplay={setReplay} onAdvance={onReplayAdvance} />}
            {tab === "Settings" && goldPanel}
            {tab === "Settings" && <SettingsPanel settings={settings} onSettings={setSettings} meta={meta} colours={colours} />}
          </div>
        </>
      ) : (
        <>
          <p className="of-muted">The heatmap, ladder and tape appear here once the first order-flow data arrives.</p>
          {goldPanel}
        </>
      )}
    </section>
  );
}
