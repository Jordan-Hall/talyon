// The brand's live calls: the schedule, one call with its join link (for
// those entitled to it), and the reminder switch.

import { useState } from "react";

import type { LiveCall } from "../api/community";
import { friendlyError } from "../api/http";
import { useApp } from "../app/context";
import { Link } from "../app/router";
import { clockOffset, msUntil } from "../community/words";
import { countdownWords, useNow } from "../ui/sections";
import { ErrorNote, Loading, Page, useLoad } from "../ui/ui";
import { Gated, MembersOnly, when } from "./community";

/** The reminder switch, as the hub has it now. */
export function useLiveAlerts(initial: boolean | null) {
  const { community } = useApp();
  const [on, setOn] = useState<boolean | null>(initial);
  const [error, setError] = useState<string | null>(null);
  const toggle = (next: boolean) => {
    setError(null);
    community
      .setLiveAlerts(next)
      .then(setOn)
      .catch((e: unknown) => setError(friendlyError(e)));
  };
  return { on, setOn, toggle, error };
}

function statusWords(c: LiveCall, now: number): string {
  if (c.status === "cancelled") return "Cancelled";
  const words = countdownWords(c.starts_ms - now, c.duration_min * 60_000);
  return words === "Ended" ? "Ended" : words;
}

function CallRow({ c, now }: { c: LiveCall; now: number }) {
  return (
    <li className="card">
      <p className="item-title">
        <Link to={`/live-calls/${c.id}`}>{c.title}</Link>
      </p>
      <p className="muted small">
        {c.educator ? `With ${c.educator.name} · ` : ""}
        {when(c.starts_ms)} · {c.duration_min} min
      </p>
      <p className="small">
        {statusWords(c, now)} {c.members_only && <MembersOnly />}
      </p>
    </li>
  );
}

function Calls() {
  const { community } = useApp();
  const [past, setPast] = useState(false);
  const [calls] = useLoad(() => community.liveCalls(past), [community, past]);
  const [alerts] = useLoad(() => community.liveAlerts(), [community]);
  const switcher = useLiveAlerts(null);
  const alertsOn = switcher.on ?? (alerts.state === "ready" ? alerts.value : null);
  const now = Date.now();
  return (
    <Page title="Live calls" intro="Weekly live sessions with the traders. Alerts on reminds you a day and 15 minutes before each call you can join.">
      <div className="toolbar">
        <div className="segmented" role="group" aria-label="Which calls">
          <button type="button" aria-pressed={!past} onClick={() => setPast(false)}>
            Coming up
          </button>
          <button type="button" aria-pressed={past} onClick={() => setPast(true)}>
            Past calls
          </button>
        </div>
        {alertsOn !== null && (
          <button type="button" className="chip" aria-pressed={alertsOn} onClick={() => switcher.toggle(!alertsOn)}>
            {alertsOn ? "🔔 Alerts on" : "🔕 Alerts off"}
          </button>
        )}
      </div>
      <ErrorNote message={switcher.error} />
      {calls.state === "loading" && <Loading what="the live calls" />}
      {calls.state === "failed" && <ErrorNote message={calls.message} />}
      {calls.state === "ready" && calls.value.length === 0 && (
        <p className="muted">{past ? "No calls have ended yet. Recordings appear here after each call." : "No call is scheduled yet. The next one appears here, and on Home, as soon as it is set."}</p>
      )}
      {calls.state === "ready" && calls.value.length > 0 && (
        <ol className="list">
          {calls.value.map((c) => (
            <CallRow key={c.id} c={c} now={now} />
          ))}
        </ol>
      )}
    </Page>
  );
}

export function LiveCallsPage() {
  return (
    <Gated name="live_calls" title="Live calls">
      <Calls />
    </Gated>
  );
}

function Call({ id }: { id: number }) {
  const { community } = useApp();
  // The hub's clock for the countdown, from /v1/live-calls/next.
  const [clock] = useLoad(async () => {
    const at = Date.now();
    const next = await community.nextLiveCall();
    return { offset: clockOffset(next.now_ms, at), alerts: next.alerts };
  }, [community]);
  const [call] = useLoad(() => community.liveCall(id), [community, id]);
  const switcher = useLiveAlerts(null);
  const localNow = useNow(call.state === "ready");
  if (call.state === "loading") return <Loading what="this call" />;
  if (call.state === "failed")
    return (
      <Page title="Live call">
        <ErrorNote message={call.message} />
        <Link to="/live-calls">All live calls</Link>
      </Page>
    );
  const c = call.value;
  const offset = clock.state === "ready" ? clock.value.offset : 0;
  const alertsOn = switcher.on ?? (clock.state === "ready" ? clock.value.alerts : null);
  const words = c.status === "cancelled" ? "Cancelled" : countdownWords(msUntil(c.starts_ms, localNow, offset), c.duration_min * 60_000);
  return (
    <Page title={c.title} intro={`${c.educator ? `With ${c.educator.name} · ` : ""}${when(c.starts_ms)} · ${c.duration_min} min`}>
      <p>
        <Link to="/live-calls">All live calls</Link>
      </p>
      <p className="countdown">{words}</p>
      {c.members_only && (
        <p>
          <MembersOnly />
        </p>
      )}
      {c.description && <p className="note-text">{c.description}</p>}
      <div className="row-actions">
        {c.entitled && c.join_url && words !== "Ended" && words !== "Cancelled" && (
          <a className="button primary" href={c.join_url} rel="noopener noreferrer" target="_blank">
            Join the call
          </a>
        )}
        {c.entitled && c.recording_url && (
          <a className="button" href={c.recording_url} rel="noopener noreferrer" target="_blank">
            Watch the recording
          </a>
        )}
        {alertsOn !== null && (
          <button type="button" className="chip" aria-pressed={alertsOn} onClick={() => switcher.toggle(!alertsOn)}>
            {alertsOn ? "🔔 Alerts on" : "🔕 Alerts off"}
          </button>
        )}
      </div>
      {!c.entitled && <p className="muted small">This call is for members. Link an MT5 account under the brand to get its join link and recording.</p>}
      {c.entitled && !c.join_url && words !== "Ended" && <p className="muted small">The join link appears here before the call starts.</p>}
      <ErrorNote message={switcher.error} />
    </Page>
  );
}

export function LiveCallPage({ id }: { id: number }) {
  return (
    <Gated name="live_calls" title="Live call">
      <Call id={id} />
    </Gated>
  );
}
