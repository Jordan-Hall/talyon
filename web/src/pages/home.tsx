// Home: the member's start page. The brand, what the hub knows about this

// member, and a card for every section, each one link from it. Sections the

// hub does not serve yet say what they will hold; nothing here is sample data.

import { siteOf } from "../api/types";
import { useEffect, useState } from "react";

import type { Account, Channel, Signal } from "../api/types";

import { useApp, useSwitch } from "../app/context";
import { ArmedAccounts } from "../trading/ArmedAccounts";

import { Link } from "../app/router";

import { clockOffset, winRateWords } from "../community/words";

import { formatWhen } from "../signals/SignalCard";

import { describe, kindLabel } from "../signals/describe";

import { ErrorNote, useLoad, type Loaded } from "../ui/ui";

import {
  SectionUnavailable,
  CountdownCard,
  EventsCard,
  moneyTone,
  moneyWords,
  SectionCard,
  StatTile,
  TradersCard,
} from "../ui/sections";

import { toCard } from "./events";

import { useLiveAlerts } from "./liveCalls";

import { toProfile } from "./traders";

/** The journal on Home: net and win rate, and Log a trade. */

function JournalHome() {
  const { community } = useApp();

  const [summary] = useLoad(() => community.journalSummary(), [community]);

  return (
    <SectionCard title="Journal" icon="journal" to="/journal" wide>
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

function count<T>(loaded: Loaded<T[]>): string {
  return loaded.state === "ready"
    ? String(loaded.value.length)
    : loaded.state === "loading"
      ? "…"
      : "—";
}

export function HomePage() {
  const { hub, brand, user } = useApp();

  const [logoBroken, setLogoBroken] = useState(false);

  const [accounts] = useLoad<Account[]>(() => hub.accounts(), [hub]);

  const [channels] = useLoad<Channel[]>(() => hub.channels(), [hub]);

  const [latest] = useLoad<Signal[]>(() => hub.signalHistory(0, 1), [hub]);

  const journalOn = useSwitch("journal");

  const liveOn = useSwitch("live_calls");

  const eventsOn = useSwitch("hubs_and_events");

  const tradersOn = useSwitch("trader_profiles");

  useEffect(() => {
    document.title = `Home · ${siteOf(brand).name}`;
  }, [brand]);

  const newest = latest.state === "ready" ? (latest.value[0] ?? null) : null;

  const firstName = user?.name.trim().split(/\s+/)[0] ?? "";

  return (
    <div className="home">
      <section className="hero" aria-labelledby="page-title">
        <div className="hero-top">
          {brand.logo_url && !logoBroken ? (
            <img
              className="hero-mark"
              src={brand.logo_url}
              alt=""
              width={36}
              height={36}
              onError={() => setLogoBroken(true)}
            />
          ) : (
            <span className="hero-mark brand-mark" aria-hidden="true">
              {siteOf(brand).name.charAt(0).toUpperCase()}
            </span>
          )}

          <span className="hero-brand">{siteOf(brand).name}</span>
        </div>

        <h1 id="page-title" className="hero-greeting">
          {greeting(new Date().getHours())}

          {firstName && `, ${firstName}`}
        </h1>

        <p className="muted">Everything at {siteOf(brand).name} in one place.</p>
        <div className="hero-actions">
          <Link to="/trade" className="button primary">
            Open Trades
          </Link>
          <Link to="/chart" className="button">
            Open chart
          </Link>
        </div>

        <dl className="snapshot">
          <StatTile
            label="MT5 accounts"
            value={count(accounts)}
            caption="linked to this login"
          />

          <StatTile
            label="Channels"
            value={count(channels)}
            caption="you can follow"
          />

          <StatTile
            label="Latest signal"
            value={
              newest
                ? formatWhen(newest.at_ms)
                : latest.state === "loading"
                  ? "…"
                  : "—"
            }
            caption={newest ? newest.channel || "Channel" : undefined}
          />
        </dl>

        <p className="muted small">
          <Link to="/trade">Connect an MT5 account</Link> to see equity,
          open trades and broker history.
        </p>
      </section>

      <ArmedAccounts />

      <div className="sections">
        <SectionCard title="Signals" icon="signals" to="/signals">
          {newest ? (
            <>
              <p className="item-title">
                {describe(newest)[0] ?? kindLabel(newest)}
              </p>

              <p className="muted small">
                {newest.channel || "Channel"} · {formatWhen(newest.at_ms)}
              </p>
            </>
          ) : (
            <p className="muted small">
              Calls from your channels in plain English, newest first, with the
              channel's own words.
            </p>
          )}
        </SectionCard>

        <SectionCard title="Channels" icon="channels" to="/channels">
          <p className="muted small">
            Each channel's record over the last 30 days, and its own history of
            calls.
          </p>
        </SectionCard>

        <SectionCard title="Chart" icon="chart" to="/chart">
          <p className="muted small">
            Live price charts, and the lines your traders share.
          </p>
        </SectionCard>

        <SectionCard title="Trades" icon="trades" to="/trade">
          <p>
            Your open positions, pending orders and account balance. Place and
            manage trades with the same engine as the app.
          </p>
        </SectionCard>

        {journalOn ? (
          <JournalHome />
        ) : (
          <SectionCard title="Journal" icon="journal" wide>
            <SectionUnavailable>
              The journal is not turned on for your brand yet.

            </SectionUnavailable>
          </SectionCard>
        )}

        <SectionCard title="Market news" icon="news" to="/calendar">
          <p>
            This week’s economic releases, impact filters and trading calendar.
          </p>
        </SectionCard>

        <SectionCard title="Mobile & desktop apps" icon="trades" to="/app">
          <p className="muted small">
            Download the Android APK or install the 240fps+ native Windows, macOS
            and Linux desktop apps.
          </p>
        </SectionCard>
      </div>

      <h2 className="group-title">Learn and connect</h2>

      <div className="sections">
        {liveOn ? <LiveHome /> : <CountdownCard session={null} />}

        {tradersOn ? <TradersHome /> : <TradersCard profiles={null} />}

        {eventsOn ? <EventsHome /> : <EventsCard events={null} />}
      </div>
    </div>
  );
}
