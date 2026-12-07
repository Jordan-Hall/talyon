// "Connect your gold data": where gold order flow comes from on an XAUUSD
// chart, and the member's own data connection. The key typed here goes only
// into this page's memory (and this tab's sessionStorage if the member asks),
// then straight to their provider.

import { useEffect, useId, useState, type ClipboardEvent } from "react";

import type { ConnectorState } from "./connector";
import { forgetCredentials, heldCredentials, holdCredentials, loadGoldPrefs, saveGoldPrefs, type GoldCredentials, type GoldPrefs, type GoldSource } from "./credentials";
import { contractWords, loadGoldEngine, type DepthSource, type GoldRoot } from "./engine";
import { BUY_LINK, BUY_PRICE, BUY_STEPS, checkAddress, LEGAL_TEXT, splitPasted, PROVIDERS, provider as providerById, type ProviderId } from "./providers";
import { capital, GOLD, ownLabel, type CmeMarket } from "./markets";
import { testConnection, type GoldRunner, type RunnerDeps, type TestResult } from "./runner";

export const SOURCE_LABEL: Record<GoldSource, string> = {
  own: "Your own data (COMEX futures)",
  brand: "Your brand's data",
  broker: "Broker depth: this broker's own liquidity, not the whole market",
};

/** The runner's state in plain words, with a shape so colour is never the only cue. */
export function goldStateWords(s: ConnectorState): string {
  switch (s.kind) {
    case "connecting": return "↻ Connecting to your data provider…";
    case "signing_in": return "↻ Signing in to your data provider…";
    case "live": return "● Live";
    case "retrying": return `↻ ${s.reached ? "Connection lost" : "Could not connect to your data provider"}. Trying again in ${Math.ceil(s.inMs / 1000)} s.`;
    case "refused": case "blocked": return `▲ ${s.words}`;
    case "stopped": return "○ Not connected.";
  }
}

export interface GoldDataPanelProps {
  userId: number | string | null;
  runner: GoldRunner;
  /** The brand offers its own licensed gold feed (`GET /v1/orderflow` → brand_gold.offered). */
  brandOffered: boolean;
  source: GoldSource;
  /** The chart's market; gold when not given. */
  market?: CmeMarket;
  onSource(s: GoldSource): void;
  /** "Live now: …", worked out by the view. */
  liveLine: string;
  /** For tests: the engine and socket used by "Test connection". */
  testDeps?: RunnerDeps;
  now?: () => number;
}

export function GoldDataPanel({ userId, runner, brandOffered, source, market = GOLD, onSource, liveLine, testDeps, now = () => Date.now() }: GoldDataPanelProps) {
  const id = useId();
  const gold = market.sym === GOLD.sym;
  const [prefs, setPrefsState] = useState<GoldPrefs>(() => loadGoldPrefs(userId));
  const held = heldCredentials(userId);
  const [address, setAddress] = useState(held?.creds.address ?? "");
  const [token, setToken] = useState(held?.creds.token ?? "");
  const [remember, setRemember] = useState(held?.remembered ?? false);
  const [note, setNote] = useState("");
  const [test, setTest] = useState<TestResult | null>(null);
  const [testing, setTesting] = useState(false);
  const [, setRev] = useState(0);
  useEffect(() => { setTest(null); setNote(""); }, [market]);
  useEffect(() => runner.onChange(() => setRev((r) => r + 1)), [runner]);

  function onPaste(e: ClipboardEvent<HTMLInputElement>) {
    const both = splitPasted(e.clipboardData.getData("text"));
    if (!both) return;
    e.preventDefault();
    setAddress(both.address); setToken(both.token); setTest(null); setNote("");
  }

  const setPrefs = (p: GoldPrefs) => { setPrefsState(p); saveGoldPrefs(userId, { ...p, source }); };
  const chosen = providerById(prefs.provider);

  function creds(): GoldCredentials | null {
    const a = checkAddress(address);
    if (!a.ok) { setNote(a.reason); return null; }
    if (!token.trim()) { setNote("Enter the key your provider gave you."); return null; }
    setNote("");
    return { address: a.url, token: token.trim(), depth: prefs.depth, root: prefs.root };
  }

  function connect() {
    const c = creds();
    if (!c) return;
    holdCredentials(userId, c, remember);
    saveGoldPrefs(userId, { ...prefs, source });
    void runner.connect(c, market);
  }

  async function runTest() {
    const c = creds();
    if (!c) return;
    setTesting(true); setTest(null);
    try {
      setTest(await testConnection(c, testDeps ?? { engine: loadGoldEngine }, (k) => contractWords(k.short, now()), market));
    } finally {
      setTesting(false);
    }
  }

  function forget() {
    runner.disconnect();
    forgetCredentials(userId);
    setToken(""); setRemember(false); setTest(null);
  }

  function changeRemember(on: boolean) {
    setRemember(on);
    const h = heldCredentials(userId);
    if (h) holdCredentials(userId, h.creds, on);
  }

  return (
    <section className="of-gold" aria-labelledby={`${id}-title`}>
      <h3 id={`${id}-title`}>{gold ? "Connect your gold data" : "Connect your market data"}</h3>
      <p className="of-muted">
        {gold
          ? "Spot gold has no central order book, so gold order flow comes from COMEX gold futures and is lined up with your spot chart."
          : `${capital(market.name)} order flow comes from ${market.exchange} futures (${market.root}) and is lined up with your broker's ${market.sym} chart. It uses the same connection as your other futures data.`}
      </p>
      <p role="status" className="of-gold-live">{liveLine}</p>

      <fieldset>
        <legend>Where {gold ? "gold " : ""}order flow comes from</legend>
        <label>
          <input type="radio" name={`${id}-source`} checked={source === "own"} onChange={() => onSource("own")} />{" "}
          {ownLabel(market)}
        </label>
        {gold && brandOffered && (
          <label>
            <input type="radio" name={`${id}-source`} checked={source === "brand"} onChange={() => onSource("brand")} />{" "}
            {SOURCE_LABEL.brand}
          </label>
        )}
        <label aria-disabled="true">
          <input type="radio" name={`${id}-source`} disabled checked={false} onChange={() => undefined} />{" "}
          {SOURCE_LABEL.broker} <span className="of-tag">not available yet</span>
        </label>
      </fieldset>

      {source === "own" && (
        <form className="of-gold-form" onSubmit={(e) => { e.preventDefault(); connect(); }}>
          <p className="of-gold-legal">{LEGAL_TEXT}</p>
          <label>Your data provider
            <select value={prefs.provider} onChange={(e) => { setTest(null); setPrefs({ ...prefs, provider: e.target.value as ProviderId }); }}>
              {PROVIDERS.map((p) => (
                <option key={p.id} value={p.id} disabled={!!p.unavailable}>{p.name}{p.unavailable ? " (not available here)" : ""}</option>
              ))}
            </select>
          </label>
          <ul className="of-muted of-gold-providers">
            {PROVIDERS.filter((p) => p.unavailable).map((p) => <li key={p.id}>{p.name}: {p.unavailable}</li>)}
          </ul>
          {chosen.unavailable ? (
            <p className="of-caution" role="status">▲ {chosen.unavailable}</p>
          ) : (
            <>
              <details className="of-gold-buy">
                <summary>I don't have this data yet: how to buy it</summary>
                <ol>{BUY_STEPS.map((s) => <li key={s}>{s}</li>)}</ol>
                {!gold && <p className="of-muted">Ask for real-time {market.exchange} {market.name} futures too. Each exchange (CME, CBOT, NYMEX, COMEX) is billed separately.</p>}
                <p className="of-muted">{BUY_PRICE}</p>
                <a href={BUY_LINK} target="_blank" rel="noreferrer">Open dxFeed for individuals</a>
              </details>
              <p className="of-muted">Paste your provider's whole message into either box. It fills both.</p>
              <label>Address
                <input type="url" inputMode="url" autoComplete="off" spellCheck={false} placeholder="wss://" value={address} onPaste={onPaste} onChange={(e) => setAddress(e.target.value)} />
              </label>
              <label>Key
                <input type="password" autoComplete="off" spellCheck={false} value={token} onPaste={onPaste} onChange={(e) => setToken(e.target.value)} />
              </label>
              <details className="of-gold-buy">
              <summary>Advanced: depth type and contract</summary>
              <fieldset>
                <legend>Depth</legend>
                {([["glbx", "Price levels (glbx)"], ["GLBX", "Every order (GLBX)"]] as [DepthSource, string][]).map(([v, label]) => (
                  <label key={v}>
                    <input type="radio" name={`${id}-depth`} checked={prefs.depth === v} onChange={() => setPrefs({ ...prefs, depth: v })} />{" "}{label}
                  </label>
                ))}
              </fieldset>
              {market.micro && <fieldset>
                <legend>Contract</legend>
                {((gold ? [["GC", "GC: gold, 100 oz"], ["MGC", "MGC: micro gold, 10 oz"]] : [["GC", `${market.root}: ${market.name}`], ["MGC", `${market.micro}: micro ${market.name}`]]) as [GoldRoot, string][]).map(([v, label]) => (
                  <label key={v}>
                    <input type="radio" name={`${id}-root`} checked={prefs.root === v} onChange={() => setPrefs({ ...prefs, root: v })} />{" "}{label}
                  </label>
                ))}
              </fieldset>}
              </details>
              <label>
                <input type="checkbox" checked={remember} onChange={(e) => changeRemember(e.target.checked)} />{" "}
                Remember until I close this tab
              </label>
              {note && <p className="of-caution" role="alert">▲ {note}</p>}
              {test && <p className={test.ok ? "of-muted" : "of-caution"} role="status">{test.ok ? "✓ " : "▲ "}{test.words}</p>}
              <div className="of-controls">
                <button type="button" className="button" disabled={testing} onClick={() => void runTest()}>{testing ? "Testing the connection…" : "Test connection"}</button>
                <button type="submit" className="button primary">{runner.running ? "Connect again" : "Connect"}</button>
                {runner.running && <button type="button" className="button" onClick={() => runner.disconnect()}>Disconnect</button>}
                <button type="button" className="button" onClick={forget}>Forget my key</button>
              </div>
              <p className="of-muted">Connection: {goldStateWords(runner.state)}</p>
              {runner.notice && <p className="of-muted">Your provider said: {runner.notice}</p>}
            </>
          )}
        </form>
      )}
    </section>
  );
}

