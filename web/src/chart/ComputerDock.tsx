// A conversation, beside the chart, with the AI on the member's own computer.
// Anything it suggests waits for a click here.
import { useStudyEngine } from "./studies";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Computers, computerWords, readyTool, readyTools, type ComputerEvent, type ComputerThread, type OwnComputer } from "../api/computers";
import type { Hub } from "../api/hub";
import { HubError, friendlyError } from "../api/http";
import { Link } from "../app/router";
import { readSuggestion, suggestionAction, suggestionWords, type Suggestion } from "./suggestions";

interface Props {
  hub: Hub;
  symbols: readonly string[];
  price: (symbol: string, v: number) => string;
  context: () => unknown;
  onSuggestion: (s: Suggestion) => Promise<void>;
  onClose: () => void;
}

const lookedUp = (name: string) => `Looked up ${name.replace(/^(get|list)_/, "").replace(/_/g, " ")}`;

export function ComputerDock({ hub, symbols, price, context, onSuggestion, onClose }: Props) {
  const api = useMemo(() => new Computers(hub), [hub]);
  // So the AI can be offered them, and its suggestions read.
  useStudyEngine(true);
  const [computers, setComputers] = useState<OwnComputer[] | null>(null);
  const [chosen, setChosen] = useState<number | null>(null);
  const [threads, setThreads] = useState<ComputerThread[]>([]);
  const [thread, setThread] = useState("");
  const [providerId, setProviderId] = useState("");
  const [model, setModel] = useState("");
  const [effort, setEffort] = useState("");
  const [events, setEvents] = useState<ComputerEvent[]>([]);
  const [live, setLive] = useState("");
  const [running, setRunning] = useState(false);
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const log = useRef<HTMLDivElement | null>(null);

  const ready = (computers ?? []).filter(readyTool);
  const on = ready.find((c) => c.id === chosen) ?? ready[0];
  const onId = on?.id ?? null;

  const run = useCallback(async (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try { await work(); } catch (e) { setError(friendlyError(e)); } finally { setBusy(false); }
  }, []);

  // Until one can answer, so that a computer being switched on appears by itself.
  useEffect(() => {
    if (onId !== null) return;
    let alive = true;
    const look = () => api.list().then(
      (r) => { if (alive) { setComputers(r.computers); setError(null); } },
      (e: unknown) => { if (alive) setError(friendlyError(e)); },
    );
    void look();
    const t = window.setInterval(() => void look(), 5_000);
    return () => { alive = false; window.clearInterval(t); };
  }, [api, onId]);

  useEffect(() => {
    if (onId === null) return;
    let alive = true;
    api.threads(onId).then((r) => { if (alive) setThreads(r.threads); }, (e: unknown) => { if (alive) setError(friendlyError(e)); });
    return () => { alive = false; };
  }, [api, onId]);

  useEffect(() => {
    setEvents([]);
    setLive("");
    setRunning(false);
    setDeleting(false);
    if (onId === null || !thread) return;
    let alive = true;
    const pause = (ms: number) => new Promise((r) => window.setTimeout(r, ms));
    void (async () => {
      let [seq, seen, busyThere, wait, failing] = [0, 0, false, 0, false];
      while (alive) {
        try {
          const r = await api.events(onId, thread, seq, seen, busyThere, wait);
          if (!alive) return;
          [seq, seen, busyThere, wait] = [r.seq, r.live_len, r.running, 15];
          setEvents((all) => { const last = all.at(-1)?.seq ?? 0; return [...all, ...r.events.filter((e) => e.seq > last)]; });
          setLive(r.live);
          setRunning(r.running);
          if (failing) { failing = false; setError(null); }
          await pause(r.running ? 500 : 1_000);
        } catch (e) {
          if (!alive) return;
          failing = true;
          setError(friendlyError(e));
          if (e instanceof HubError && e.status >= 400 && e.status < 500 && e.status !== 429) return;
          await pause(5_000);
        }
      }
    })();
    return () => { alive = false; };
  }, [api, onId, thread]);

  useEffect(() => { if (log.current) log.current.scrollTop = log.current.scrollHeight; }, [events, live]);

  const decided = new Map(events.filter((e) => e.kind === "decided").map((e) => [e.id, e.accepted]));
  const tools = on ? readyTools(on) : [];
  const tool = tools.find((t) => t.id === providerId) ?? tools[0];

  const send = () => {
    const said = text.trim();
    if (!said || !on || busy || running) return;
    void run(async () => {
      const t = thread || (await api.create(on.id, model, tool?.id, effort || undefined)).id;
      setThread(t);
      await api.send(on.id, t, said, context());
      setText("");
      setThreads((await api.threads(on.id)).threads);
    });
  };

  return (
    <aside className="uc-ai-dock" aria-label="Your computer's AI">
      <div className="uc-dom-head">
        <strong>Your computer&rsquo;s AI</strong>
        <button type="button" className="uc-btn" onClick={onClose} aria-label="Close your computer's AI">✕</button>
      </div>
      {error && <p className="error" role="alert">{error}</p>}
      {computers === null && !error && <p className="uc-palette-empty">Looking for your computers…</p>}
      {computers !== null && !on && (
        <div className="uc-ai-log">
          {computers.map((c) => <p key={c.id}><strong>{c.name}</strong> {computerWords(c)}</p>)}
          {computers.length === 0 && <p>Use the AI you already have on your own computer. It answers here with your subscription, and your sign-in stays on that computer.</p>}
          <Link to="/account/security">Add a computer</Link>
        </div>
      )}
      {on && (
        <>
          <div className="uc-ai-pick">
            <select aria-label="Chat" value={thread} onChange={(e) => setThread(e.target.value)}>
              <option value="">New chat</option>
              {threads.map((t) => <option key={t.id} value={t.id}>{t.title || "Untitled"}{t.running ? ", answering" : ""}</option>)}
            </select>
            {thread ? (
              <button type="button" className="uc-btn" disabled={busy} onClick={() => {
                if (!deleting) { setDeleting(true); return; }
                void run(async () => {
                  await api.forget(on.id, thread);
                  setThread("");
                  setThreads((await api.threads(on.id)).threads);
                });
              }}>{deleting ? "Delete this chat" : "Delete"}</button>
            ) : (
              <>
                {ready.length > 1 && (
                  <select aria-label="Computer" value={on.id} onChange={(e) => { setChosen(Number(e.target.value)); setProviderId(""); setModel(""); setEffort(""); }}>
                    {ready.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
                  </select>
                )}
                {tools.length > 1 && (
                  <select aria-label="AI Provider" value={tool?.id ?? ""} onChange={(e) => { setProviderId(e.target.value); setModel(""); setEffort(""); }}>
                    {tools.map((t) => <option key={t.id} value={t.id}>{t.name || t.id}</option>)}
                  </select>
                )}
                <select aria-label="Model" value={model} onChange={(e) => setModel(e.target.value)}>
                  <option value="">Default model</option>
                  {tool?.models.map((m) => <option key={m} value={m}>{m.charAt(0).toUpperCase() + m.slice(1)}</option>)}
                </select>
                {(tool?.efforts.length ?? 0) > 0 && (
                  <select aria-label="Reasoning effort" value={effort} onChange={(e) => setEffort(e.target.value)}>
                    <option value="">Effort: Medium</option>
                    {tool!.efforts.map((ef) => <option key={ef} value={ef}>{ef.charAt(0).toUpperCase() + ef.slice(1)}</option>)}
                  </select>
                )}
              </>
            )}
          </div>
          <div className="uc-ai-log" ref={log} aria-live="polite">
            {!thread && <p className="muted">{tool?.name} on {on.name} answers. It is sent this chart&rsquo;s candles and can read your account. It can suggest changes; nothing happens until you accept. It is not financial advice.</p>}
            {events.map((e) => {
              if (e.kind === "user") return <p key={e.seq} className="uc-ai-mine">{e.text}</p>;
              if (e.kind === "text") return <p key={e.seq}>{e.text}</p>;
              if (e.kind === "tool") return e.name.startsWith("propose_") ? null : <p key={e.seq} className="muted">{lookedUp(e.name)}</p>;
              if (e.kind === "error") return <p key={e.seq} className="error">{e.text}</p>;
              if (e.kind === "stopped") return <p key={e.seq} className="muted">Stopped.</p>;
              if (e.kind !== "proposal") return null;
              const s = readSuggestion(e.name, e.args, symbols);
              const answer = decided.get(e.id);
              const decide = (yes: boolean) => void run(async () => {
                // Claimed on the computer first, so two devices cannot both carry it out.
                await api.decide(on.id, thread, e.id, yes);
                if (yes && s) await onSuggestion(s);
              });
              return (
                <div key={e.seq} className="uc-ai-card">
                  <p>{s ? suggestionWords(s, price) : "It suggested something that cannot be done on this chart."}</p>
                  {answer !== undefined ? <p className="muted">{answer ? "Accepted" : "Declined"}</p> : (
                    <div className="uc-btn-group">
                      {s && <button type="button" className="uc-chip uc-chip-primary" disabled={busy} onClick={() => decide(true)}>{suggestionAction(s)}</button>}
                      <button type="button" className="uc-chip" disabled={busy} onClick={() => decide(false)}>Decline</button>
                    </div>
                  )}
                </div>
              );
            })}
            {live ? <p>{live}</p> : running && <p className="muted">Thinking…</p>}
          </div>
          <form className="uc-ai-ask" onSubmit={(e) => { e.preventDefault(); send(); }}>
            <textarea aria-label="Ask about this chart" placeholder="Ask about this chart" rows={2} maxLength={4000} value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); send(); } }} />
            {running
              ? <button type="button" className="uc-chip" disabled={busy} onClick={() => void run(async () => { await api.stop(on.id, thread); })}>Stop</button>
              : <button className="uc-chip uc-chip-primary" disabled={busy || !text.trim()}>{busy ? "Sending…" : "Send"}</button>}
          </form>
        </>
      )}
    </aside>
  );
}
