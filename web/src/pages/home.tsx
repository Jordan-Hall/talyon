// Home is Today: how the account stands, what is waiting, and what is next.
// Each card opens the place it belongs to, and nothing here is sample data.

import { useEffect, useMemo, useState } from "react";

import { array, num, object, str, withDefault } from "../api/decode";
import type { Signal } from "../api/types";
import { siteOf } from "../api/types";
import { useApp, useSwitch } from "../app/context";
import { PageTitle } from "../app/PageTitle";
import { Link } from "../app/router";
import { clockOffset, winRateWords } from "../community/words";
import { ConnectCard } from "../components/ConnectCard";
import { formatWhen } from "../signals/SignalCard";
import { describe, kindLabel } from "../signals/describe";
import { ArmedAccounts } from "../trading/ArmedAccounts";
import { useDayResult } from "../trading/day-result";
import { useDesk, useDeskLive } from "../trading/desk";
import { displayPrice, displayVolume, formatMoney } from "../trading/format";
import { ErrorNote, useLoad } from "../ui/ui";
import { CountdownCard, EventsCard, moneyTone, moneyWords, SectionCard, StatTile, TradersCard } from "../ui/sections";
import { toCard } from "./events";
import { useLiveAlerts } from "./liveCalls";
import { toProfile } from "./traders";

/** The journal on Home: net and win rate, and Log a trade. */

function JournalHome() {
  const { community } = useApp();

  const [summary] = useLoad(() => community.journalSummary(), [community]);

  return (
    <SectionCard title="Journal" icon="journal" to="/history">
      {summary.state === "loading" && (
        <p className="muted small">Loading your journal…</p>
      )}

      {summary.state === "failed" && (
        <p className="muted small">
          Your journal did not load: {summary.message}
        </p>
      )}

      {summary.state === "ready" &&
        (summary.value.trades === 0 ? (
          <p className="muted small">
            No closed trades yet. Trades from the app arrive here once they
            close, and you can log a trade from elsewhere.
          </p>
        ) : (
          <dl className="snapshot">
            <StatTile
              label="Journal net"

              value={moneyWords(
                summary.value.net,
                summary.value.currencies.length === 1
                  ? (summary.value.currencies[0] ?? "")
                  : "",
              )}

              tone={moneyTone(summary.value.net)}

              caption={`${summary.value.trades} closed ${summary.value.trades === 1 ? "trade" : "trades"}`}
            />

            <StatTile
              label="Win rate"
              value={winRateWords(summary.value.win_rate)}
              caption={`${summary.value.wins} won · ${summary.value.losses} lost`}
            />
          </dl>
        ))}

      <div className="row-actions">
        <Link to="/journal/new" className="button primary">
          Log a trade
        </Link>
      </div>
    </SectionCard>
  );
}

/** The next live call, counting down by the hub's clock. */

function LiveHome() {
  const { community } = useApp();

  const [next] = useLoad(async () => {
    const at = Date.now();

    const n = await community.nextLiveCall();

    return { ...n, offset: clockOffset(n.now_ms, at) };
  }, [community]);

  const alerts = useLiveAlerts(null);

  if (next.state !== "ready") {
    return (
      <CountdownCard
        session={null}
        to="/live-calls"
        empty={
          next.state === "loading"
            ? "Loading the next live call…"
            : `The schedule did not load: ${next.message}`
        }
      />
    );
  }

  const s = next.value.session;

  const alertsOn = alerts.on ?? next.value.alerts;

  return (
    <>
      <CountdownCard
        offsetMs={next.value.offset}

        to={s ? `/live-calls/${s.id}` : "/live-calls"}

        empty="No call is scheduled yet. The next one counts down here."

        onAlerts={alerts.toggle}

        session={
          s && {
            id: String(s.id),

            title: s.title,

            host: s.educator?.name ?? "the traders",

            startsAtMs: s.starts_ms,

            durationMinutes: s.duration_min,

            alertsOn,

            joinUrl: s.entitled ? (s.join_url ?? undefined) : undefined,
          }
        }
      />

      <ErrorNote message={alerts.error} />
    </>
  );
}

function TradersHome() {
  const { community } = useApp();

  const [traders] = useLoad(() => community.traders(), [community]);

  return (
    <TradersCard
      to="/traders"

      profiles={
        traders.state === "ready"
          ? traders.value.map((t) => toProfile(t))
          : null
      }

      empty={
        traders.state === "loading"
          ? "Loading the traders…"
          : traders.state === "failed"
            ? `The traders did not load: ${traders.message}`
            : "No traders are listed yet."
      }
    />
  );
}

function EventsHome() {
  const { community } = useApp();

  const [event] = useLoad(() => community.nextEvent(), [community]);

  return (
    <EventsCard
      to="/events"

      events={
        event.state === "ready" && event.value ? [toCard(event.value)] : null
      }

      empty={
        event.state === "loading"
          ? "Loading the next event…"
          : event.state === "failed"
            ? `The events did not load: ${event.message}`
            : "Nothing is scheduled yet. The next event shows here."
      }
    />
  );
}

export function greeting(hour: number): string {
  if (hour >= 5 && hour < 12) return "Good morning";

  if (hour >= 12 && hour < 18) return "Good afternoon";

  return "Good evening";
}

/** ▲ or ▼ with the sign, so profit and loss never rest on colour. */
function result(value: number, currency: string): string {
  return Math.abs(value) < 0.005 ? formatMoney(0, currency) : `${value > 0 ? "▲ +" : "▼ −"}${formatMoney(Math.abs(value), currency)}`;
}
const tone = (value: number) => (Math.abs(value) < 0.005 ? undefined : value > 0 ? "is-pos" : "is-neg");

function OpenTrades() {
  const { state } = useDeskLive();
  if (!state) return null;
  const { positions, orders } = state;
  return (
    <SectionCard title="Open trades" icon="trades" to="/trade">
      {positions.length === 0 ? <p className="muted small">Nothing open.</p> : (
        <ul className="home-list">
          {positions.slice(0, 5).map((p) => {
            const money = p.profit + p.swap + p.commission, buy = !p.side.toLowerCase().includes("sell");
            return (
              <li key={p.ticket}>
                <span><strong>{buy ? "▲ Buy" : "▼ Sell"} {p.symbol}</strong><span className="muted small">{displayVolume(p.volume, p.symbol, state)} lots at {displayPrice(p.price_open, p.symbol, state)}{p.sl ? "" : ", no stop"}</span></span>
                <strong className={tone(money)}>{result(money, state.currency)}</strong>
              </li>
            );
          })}
        </ul>
      )}
      {positions.length > 5 && <p className="muted small">And {positions.length - 5} more.</p>}
      {orders.length > 0 && <p className="muted small">{orders.length} waiting {orders.length === 1 ? "order" : "orders"}.</p>}
    </SectionCard>
  );
}

function SignalsHome() {
  const { hub } = useApp();
  const [latest] = useLoad<Signal[]>(() => hub.signalHistory(0, 3), [hub]);
  return (
    <SectionCard title="Latest signals" icon="signals" to="/signals">
      {latest.state === "loading" && <p className="muted small">Loading your signals…</p>}
      {latest.state === "failed" && <p className="muted small">Your signals did not load: {latest.message}</p>}
      {latest.state === "ready" && latest.value.length === 0 && <p className="muted small">None yet. Each call from your channels shows here in plain English.</p>}
      {latest.state === "ready" && latest.value.length > 0 && (
        <ul className="home-list">
          {latest.value.map((s) => <li key={s.id}><span><strong>{describe(s)[0] ?? kindLabel(s)}</strong><span className="muted small">{s.channel || "Channel"}, {formatWhen(s.at_ms)}</span></span></li>)}
        </ul>
      )}
    </SectionCard>
  );
}

const newsDecoder = object({
  ok: withDefault((v: unknown) => v !== false, true),
  events: withDefault(array(object({ name: withDefault(str, ""), currency: withDefault(str, ""), importance: withDefault(str, ""), timestamp: num })), []),
});
const IMPACT: Record<string, string> = { high: "◆ High", medium: "▲ Medium", low: "● Low" };

/** What is still to come today and tomorrow, for one currency or all. */
function NewsHome() {
  const { hub } = useApp();
  const [news] = useLoad(() => hub.call("/v1/market/calendar", newsDecoder), [hub]);
  const [currency, setCurrency] = useState("");
  const now = Date.now() / 1000;
  const coming = useMemo(() => (news.state === "ready" ? news.value.events.filter((e) => e.timestamp > now && e.timestamp < now + 48 * 3600).sort((a, b) => a.timestamp - b.timestamp) : []), [news]);
  const currencies = [...new Set(coming.map((e) => e.currency).filter(Boolean))].sort();
  const shown = coming.filter((e) => !currency || e.currency === currency);
  return (
    <SectionCard title="Calendar" icon="news" to="/calendar">
      {news.state === "loading" && <p className="muted small">Loading the calendar…</p>}
      {(news.state === "failed" || (news.state === "ready" && !news.value.ok)) && <p className="muted small">The calendar did not load, so check for news before you trade.</p>}
      {currencies.length > 1 && (
        <div className="quick" role="group" aria-label="Currency">
          {["", ...currencies].map((c) => <button key={c} type="button" aria-pressed={c === currency} onClick={() => setCurrency(c)}>{c || "All"}</button>)}
        </div>
      )}
      {news.state === "ready" && news.value.ok && shown.length === 0 && <p className="muted small">Nothing scheduled in the next two days.</p>}
      <ul className="home-list">
        {shown.slice(0, 5).map((e, i) => (
          <li key={i}><span><strong>{e.currency} {e.name}</strong><span className="muted small">{IMPACT[e.importance] ?? e.importance}, {formatWhen(e.timestamp * 1000)}</span></span></li>
        ))}
      </ul>
    </SectionCard>
  );
}

function Standing() {
  const { user } = useApp();
  const { account, accounts, link } = useDesk();
  const { state } = useDeskLive();
  const day = useDayResult();
  const name = user?.name.trim().split(/\s+/)[0] ?? "";
  if (accounts?.length === 0) return <section className="hero"><div><h2 className="hero-greeting">Welcome{name && `, ${name}`}. Connect an account to begin.</h2><p className="muted">The calendar and charts already work.</p></div></section>;
  const open = state?.positions.length ?? 0;
  return (
    <section className="hero" aria-label="Today">
      <div>
        <p className="muted">{greeting(new Date().getHours())}{name && `, ${name}`}</p>
        <h2 className="hero-greeting">{!account ? "No account in use." : !state ? "Reading your account…" : open === 0 ? "Nothing open." : `${open} ${open === 1 ? "trade" : "trades"} open.`}</h2>
        <div className="hero-actions">
          <Link to="/chart" className="button primary">Open the chart</Link>
          <Link to="/trade" className="button">See your trades</Link>
        </div>
      </div>
      {state && (
        <dl className="hero-figures">
          <div><dt>Equity</dt><dd className="hero-equity">{formatMoney(state.equity, state.currency)}</dd></div>
          <div><dt>Today</dt><dd className={day ? tone(day.money) : undefined}>{day ? `${result(day.money, state.currency)}${day.pct === null ? "" : ` (${day.pct.toFixed(2)}%)`}` : "Reading…"}</dd></div>
          {link.state === "reconnecting" && <p role="status" className="muted small">Reconnecting. These are the last figures.</p>}
        </dl>
      )}
    </section>
  );
}

export function HomePage() {
  const { brand } = useApp();
  const { account } = useDesk();
  const journalOn = useSwitch("journal"), liveOn = useSwitch("live_calls"), eventsOn = useSwitch("hubs_and_events"), tradersOn = useSwitch("trader_profiles");
  useEffect(() => {
    document.title = `Home · ${siteOf(brand).name}`;
  }, [brand]);
  return (
    <div className="home">
      <PageTitle>Home</PageTitle>
      <Standing />
      {!account && <ConnectCard words="Your balance, open trades and today's result appear here." />}
      <ArmedAccounts />
      <div className="sections">
        {account && <OpenTrades />}
        <SignalsHome />
        <NewsHome />
        {journalOn && <JournalHome />}
        {liveOn && <LiveHome />}
        {tradersOn && <TradersHome />}
        {eventsOn && <EventsHome />}
      </div>
    </div>
  );
}
