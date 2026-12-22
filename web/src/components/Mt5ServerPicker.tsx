import { useEffect, useId, useState } from "react";

import { serverMode, type Mt5Search, type Mt5Server } from "../trading/mt5-accounts";
import "./Mt5ServerPicker.css";

/** Which server an account is on. `company` is empty when the name was typed. */
export interface PickedServer {
  name: string;
  company: string;
  mode: "demo" | "real";
}

const TYPING_PAUSE_MS = 250;

/**
 * Choose a broker, then one of its servers. The name is never copied by hand:
 * one wrong character looks exactly like a wrong password. A name can still be
 * typed for a broker the public list lacks.
 */
export function Mt5ServerPicker({ search, picked, onPick }: {
  readonly search: (query: string) => Promise<Mt5Search>;
  readonly picked: PickedServer | null;
  readonly onPick: (server: PickedServer | null) => void;
}) {
  const id = useId();
  const [text, setText] = useState("");
  const [ask, setAsk] = useState("");
  const [suggested, setSuggested] = useState<Mt5Search["suggested"]>([]);
  const [found, setFound] = useState<{ query: string; result: Mt5Search } | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const query = ask.trim();

  useEffect(() => {
    let live = true;
    search("").then((r) => { if (live) setSuggested(r.suggested); }, () => undefined);
    return () => { live = false; };
  }, [search]);

  useEffect(() => {
    setFailed(false);
    if (query.length < 2) return;
    let live = true;
    const timer = window.setTimeout(() => {
      search(query).then(
        (result) => { if (live) setFound({ query, result }); },
        () => { if (live) setFailed(true); },
      );
    }, TYPING_PAUSE_MS);
    return () => { live = false; window.clearTimeout(timer); };
  }, [search, query, attempt]);

  if (picked) {
    return (
      <div className="mt5-picked" role="group" aria-label="Server">
        <span><strong>{picked.name}</strong> <span className="muted small">{picked.company || "Typed by you"} · {picked.mode === "demo" ? "Demo" : "Real money"}</span></span>
        <button type="button" className="button" onClick={() => onPick(null)}>Change server</button>
      </div>
    );
  }

  const answer = query.length >= 2 && found?.query === query ? found.result : null;
  const typed = text.trim();
  const listed = answer?.brokers.some((b) => b.servers.some((s) => s.name.toLowerCase() === typed.toLowerCase()));
  const pick = (s: Mt5Server) => onPick({ name: s.name, company: s.company, mode: s.mode });
  return (
    <div className="mt5-picker" role="group" aria-label="Broker and server">
      <label className="field" htmlFor={`${id}-q`}>Broker or server
        <input id={`${id}-q`} type="search" value={text} autoComplete="off" spellCheck={false} placeholder="For example IC Markets or FTMO-Server3"
          onChange={(e) => { setText(e.target.value); setAsk(e.target.value); }}
          onKeyDown={(e) => { if (e.key === "Enter") e.preventDefault(); }} />
      </label>
      {query.length < 2 && suggested.length > 0 ? (
        <div className="chips" role="group" aria-label="Popular brokers">
          {suggested.map((b) => (
            <button key={b.name} type="button" className="chip" onClick={() => { setText(b.name); setAsk(b.query); }}>{b.name}</button>
          ))}
        </div>
      ) : null}
      <div role="status" className="muted small">
        {query.length < 2 ? null
          : failed ? "The broker list did not load."
          : !answer ? "Looking up servers…"
          // Two letters find only a broker whose whole name that is, like XM.
          : answer.brokers.length === 0 && query.length < 3 ? "Type at least 3 letters."
          : answer.brokers.length === 0 ? "No broker by that name. Check the spelling, or use the server name shown in MT5."
          : answer.truncated ? "Showing the closest matches. Type more of the name to narrow it." : null}
      </div>
      {failed ? <button type="button" className="button" onClick={() => setAttempt((n) => n + 1)}>Try again</button> : null}
      {answer && answer.brokers.length > 0 ? (
        <div className="mt5-brokers" tabIndex={0} role="region" aria-label="Servers">
          {answer.brokers.map((b) => (
            <section key={b.company} aria-label={b.company}>
              <h4>{b.company}</h4>
              <ul>
                {b.servers.map((s) => (
                  <li key={s.name}>
                    <button type="button" disabled={s.addresses.length === 0} onClick={() => pick(s)}>
                      <span>{s.name}</span>
                      <span className="muted small">{s.addresses.length === 0 ? "Not reachable" : s.mode === "demo" ? "Demo" : "Real money"}</span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      ) : null}
      {typed.length >= 3 && (answer || failed) && !listed ? (
        <button type="button" className="button" onClick={() => onPick({ name: typed, company: "", mode: serverMode(typed) })}>
          Use “{typed}” as the server name
        </button>
      ) : null}
    </div>
  );
}
