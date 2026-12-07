// Which gold source the order-flow view shows, and the page's gold runner.

import { useEffect, useRef, useState } from "react";

import type { ChartMid } from "../feed";
import { heldCredentials, loadGoldPrefs, saveGoldPrefs, type GoldSource } from "./credentials";
import { contractWords } from "./engine";
import { sharedGoldRunner, type GoldRunner } from "./runner";
import { GOLD, marketFor, ownLabel, type CmeMarket } from "./markets";
import { goldStateWords, SOURCE_LABEL } from "./GoldDataPanel";

export const GOLD_SYM = GOLD.sym;

export interface GoldChoice {
  runner: GoldRunner;
  /** The source in use: the brand's feed falls back to the member's own when the brand stops offering it. */
  source: GoldSource;
  setSource(s: GoldSource): void;
  /** The chart's market, when the member's own data can cover it. */
  market: CmeMarket | null;
  /** The chart is showing the member's own data. */
  ownGold: boolean;
}

export function useGoldSource({ userId, sym, brandOffered, runner: given, chartMid }: {
  userId: number | string | null;
  sym: string;
  brandOffered: boolean;
  runner?: GoldRunner | undefined;
  chartMid: ChartMid;
}): GoldChoice {
  const runner = given ?? sharedGoldRunner();
  const [chosen, setChosen] = useState<GoldSource>(() => loadGoldPrefs(userId).source);
  const market = marketFor(sym);
  // Only gold can come from the brand; every other market is the member's own data.
  const other = market !== null && market.sym !== GOLD_SYM;
  const source: GoldSource = other ? "own" : chosen === "brand" && !brandOffered ? "own" : chosen === "broker" ? "own" : chosen;
  const ownGold = market !== null && source === "own";

  useEffect(() => { runner.setChartMid(chartMid); }, [runner, chartMid]);

  // A key this tab already holds connects again on its own.
  useEffect(() => {
    if (!ownGold || !market) return;
    runner.select(market);
    if (runner.running || runner.state.kind !== "stopped" || (!other && chosen !== "own")) return;
    const held = heldCredentials(userId);
    if (held) void runner.connect(held.creds);
  }, [ownGold, market, other, runner, userId, chosen]);

  // Another member signing in on this page never inherits the connection.
  const firstUser = useRef(userId);
  useEffect(() => {
    if (firstUser.current === userId) return;
    firstUser.current = userId;
    runner.disconnect();
    setChosen(loadGoldPrefs(userId).source);
  }, [runner, userId]);

  return {
    runner,
    source,
    market,
    ownGold,
    setSource: (s) => {
      if (s === "broker") return;
      setChosen(s);
      saveGoldPrefs(userId, { ...loadGoldPrefs(userId), source: s });
      if (s !== "own") runner.disconnect();
    },
  };
}

const words = (m: CmeMarket) => (m.sym === GOLD_SYM ? "gold" : m.name);

/** "Live now: Your own data (COMEX futures), December 2026 (GCZ6)". Never names the provider. */
export function goldLiveLine(g: Pick<GoldChoice, "runner" | "source"> & { market?: CmeMarket | null }, brandLive: boolean, nowMs: number): string {
  if (g.source === "brand") return brandLive ? `Live now: ${SOURCE_LABEL.brand}` : `${SOURCE_LABEL.brand}: connecting…`;
  const r = g.runner, m = g.market ?? GOLD, own = ownLabel(m);
  const month = r.contract ? `, ${contractWords(r.contract.short, nowMs)}` : "";
  if (r.state.kind === "live") return `Live now: ${own}${month}`;
  if (r.running) return `${own}${month}: ${goldStateWords(r.state)}`;
  return `Nothing is live for ${words(m)} yet. Connect your own data to see ${words(m)} order flow.`;
}
