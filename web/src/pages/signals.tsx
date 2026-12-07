// Signals, one page: the inbox (every signal, newest first, with older ones
// behind "Show older signals"), how each channel has performed, and the
// channel settings of the connected account. One channel's page hangs off it.

import { useCallback, useEffect, useState, type ReactNode } from "react";

import { friendlyError } from "../api/http";
import type { Channel, ChannelRecord, Signal } from "../api/types";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { SignalCard } from "../signals/SignalCard";
import { ErrorNote, Loading, Page, SubTabs, useLoad } from "../ui/ui";
import { NotEntitled } from "./shared";

const PAGE = 30;

/** Pages of history, newest first, with "show older". */
function useHistory(channel?: number) {
  const { hub } = useApp();
  const [signals, setSignals] = useState<Signal[]>([]);
  const [state, setState] = useState<"loading" | "idle" | "end">("loading");
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(
    (before: number, replace: boolean) => {
      setState("loading");
      setError(null);
      let live = true;
      hub
        .signalHistory(before, PAGE, channel)
        .then((page) => {
          if (!live) return;
          setSignals((old) => (replace ? page : [...old, ...page]));
          setState(page.length < PAGE ? "end" : "idle");
        })
        .catch((e: unknown) => {
          if (!live) return;
          setError(friendlyError(e));
          setState("idle");
        });
      return () => {
        live = false;
      };
    },
    [hub, channel],
  );

  useEffect(() => load(0, true), [load]);

  const older = () => {
    const last = signals[signals.length - 1];
    if (last) load(last.id, false);
  };
  return { signals, state, error, older };
}

function History({ channel, showChannel }: { channel?: number; showChannel: boolean }) {
  const { signals, state, error, older } = useHistory(channel);
  return (
    <>
      <ErrorNote message={error} />
      {signals.length === 0 && state === "end" && !error && (channel === undefined ? <NotEntitled /> : <p className="muted">No signals from this channel yet. Each call it posts shows here, in plain English, the moment it arrives.</p>)}
      <ol className="list" aria-label="Signals, newest first">
        {signals.map((s) => (
          <li key={s.id}>
            <SignalCard signal={s} showChannel={showChannel} />
          </li>
        ))}
      </ol>
      {state === "loading" && <Loading what="signals" />}
      {state === "idle" && signals.length > 0 && (
        <button type="button" onClick={older}>
          Show older signals
        </button>
      )}
      {state === "end" && signals.length > 0 && <p className="muted">That is everything.</p>}
    </>
  );
}

export type SignalsView = "inbox" | "performance" | "settings";

const SIGNALS_INTRO: Record<SignalsView, string> = {
  inbox: "Every signal from your channels, newest first, with what it means in plain English.",
  performance: "The signal channels you receive, and how their calls have turned out.",
  settings: "Which channels trade on your account, how, and the signals waiting for your answer.",
};

/** `settings` is the connected account's channel settings, handed in so this page stays light. */
export function SignalsPage({ view = "inbox", settings }: { view?: SignalsView; settings?: ReactNode }) {
  return (
    <Page title="Signals" intro={SIGNALS_INTRO[view]}>
      <SubTabs
        label="Signals views"
        tabs={[
          { to: "/signals", label: "Inbox", current: view === "inbox" },
          { to: "/signals/performance", label: "Performance", current: view === "performance" },
          { to: "/signals/settings", label: "Channel settings", current: view === "settings" },
        ]}
      />
      {view === "inbox" && <History showChannel />}
      {view === "performance" && <ChannelList />}
      {view === "settings" && settings}
    </Page>
  );
}

function RecordSummary({ record, days }: { record: ChannelRecord; days: number }) {
  const settled = record.won + record.lost;
  return (
    <>
    <dl className="stats">
      <div>
        <dt>Trades called</dt>
        <dd>{record.calls}</dd>
      </div>
      <div>
        <dt>Reached a target</dt>
        <dd>{record.won}</dd>
      </div>
      <div>
        <dt>Hit the stop</dt>
        <dd>{record.lost}</dd>
      </div>
      <div>
        <dt>Win rate</dt>
        <dd>{record.win_rate !== null && settled > 0 ? `${Math.round(record.win_rate * 100)}%` : "Not enough yet"}</dd>
      </div>
    </dl>
    <p className="muted small">Last {days} days.</p>
    </>
  );
}

function ChannelList() {
  const { hub } = useApp();
  const [data] = useLoad(async () => {
    const [channels, records] = await Promise.all([hub.channels(), hub.channelRecords(30)]);
    return { channels, records };
  }, [hub]);

  return (
    <>
      {data.state === "loading" && <Loading what="channels" />}
      {data.state === "failed" && <ErrorNote message={data.message} />}
      {data.state === "ready" && data.value.channels.length === 0 && <NotEntitled />}
      {data.state === "ready" && data.value.channels.length > 0 && (
        <>
          <ul className="list">
            {data.value.channels.map((c) => {
              const record = data.value.records.records.find((r) => r.channel_id === c.id);
              return (
                <li key={c.id}>
                  <ChannelCard channel={c} record={record} days={data.value.records.days} />
                </li>
              );
            })}
          </ul>
          <RecordNote />
        </>
      )}
    </>
  );
}

function ChannelCard({ channel, record, days }: { channel: Channel; record: ChannelRecord | undefined; days: number }) {
  return (
    <article className="card">
      <h2 className="card-title">
        <Link to={`/channels/${channel.id}`}>{channel.name || "Channel"}</Link>
      </h2>
      {channel.default_symbol && <p className="muted small">Mostly trades {channel.default_symbol}</p>}
      {record ? <RecordSummary record={record} days={days} /> : <p className="muted">No record yet. It builds as this channel's calls reach a target or the stop.</p>}
    </article>
  );
}

function RecordNote() {
  return (
    <p className="muted small">
      Records follow each call on live prices. They estimate how the channel did, not how any account did, and can miss a price touched for a few
      seconds.
    </p>
  );
}

export function ChannelPage({ id }: { id: number }) {
  const { hub } = useApp();
  const [data] = useLoad(async () => {
    const [channels, records] = await Promise.all([hub.channels(), hub.channelRecords(30)]);
    return { channel: channels.find((c) => c.id === id) ?? null, record: records.records.find((r) => r.channel_id === id), days: records.days };
  }, [hub, id]);

  if (data.state === "loading") return <Loading what="the channel" />;
  if (data.state === "failed") return <ErrorNote message={data.message} />;
  const { channel, record, days } = data.value;
  if (!channel) {
    return (
      <Page title="Channel not found">
        <p>This channel is not one of yours, or it has closed.</p>
        <p>
          <Link to="/signals/performance">See your channels</Link>
        </p>
      </Page>
    );
  }
  return (
    <Page title={channel.name || "Channel"} intro={channel.default_symbol ? `Mostly trades ${channel.default_symbol}.` : undefined}>
      {record ? <RecordSummary record={record} days={days} /> : <p className="muted">No record yet. It builds as this channel's calls reach a target or the stop.</p>}
      <RecordNote />
      <h2>Signals</h2>
      <History channel={id} showChannel={false} />
    </Page>
  );
}
