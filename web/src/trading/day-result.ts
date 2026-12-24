// How the account has done since midnight UTC, the day the rules count by.
import { useEffect, useState } from "react";

import { array } from "../api/decode";
import { dealDecoder, type CoreState } from "../api/trading";
import { useDesk, useDeskLive } from "./desk";

type Deal = { time: number; profit: number; swap: number; commission: number };
export interface DayResult { money: number; pct: number | null }
/** Closed trades today and what is open now, against what the day began with. */
export function dayResult(deals: readonly Deal[], state: Pick<CoreState, "balance" | "positions">, nowMs: number): DayResult {
  const midnight = Math.floor(nowMs / 86_400_000) * 86_400;
  const closed = deals.filter((d) => d.time >= midnight).reduce((sum, d) => sum + d.profit + d.swap + d.commission, 0);
  const open = state.positions.reduce((sum, p) => sum + p.profit + p.swap + p.commission, 0);
  const began = state.balance - closed, money = closed + open;
  return { money, pct: began > 0 ? (money / began) * 100 : null };
}

/** Null until the account and today's deals are known. */
export function useDayResult(): DayResult | null {
  const { trading, account, link } = useDesk();
  const { state } = useDeskLive();
  const [read, setRead] = useState<{ trading: unknown; deals: Deal[] } | null>(null);
  const on = link.state === "on" && account !== null, open = state?.positions.map((p) => p.ticket).join() ?? "", balance = state?.balance;
  useEffect(() => {
    if (!on) return;
    let live = true;
    const now = Math.floor(Date.now() / 1000);
    void trading.core(`/deals?from=${Math.floor(now / 86_400) * 86_400}&to=${now + 60}`, array(dealDecoder))
      .then((deals) => { if (live) setRead({ trading, deals }); }, () => undefined);
    return () => { live = false; };
  }, [trading, on, open, balance]);
  return state && read && read.trading === trading ? dayResult(read.deals, state, Date.now()) : null;
}
