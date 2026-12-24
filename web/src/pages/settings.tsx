// Settings: one page each for the accounts, how the site looks, the AI that may
// use this login, the member's data, and what this is. The frame lists them.

import type { ReactNode } from "react";

import { siteOf } from "../api/types";
import { accountKind, accountLabel } from "../api/paper-desk";
import { useApp } from "../app/context";
import { TabChoice } from "../app/Frame";
import { Link } from "../app/router";
import { ArmedAccounts } from "../trading/ArmedAccounts";
import { useDesk } from "../trading/desk";
import { ErrorNote, Page } from "../ui/ui";
import { AccessTokens } from "./accessTokens";
import { YourData } from "./account";
import { OwnComputers } from "./computers";

export type SettingsView = "accounts" | "appearance" | "ai" | "data" | "about" | null;

function Accounts({ title = "Accounts and arming" }: { title?: string }) {
  const { brand } = useApp();
  const { desk, accounts, account: current, problem } = useDesk();
  return (
    <Page title={title}>
      <section className="card">
        <ErrorNote message={problem} />
        {accounts === null && !problem && <p role="status" className="muted">Loading your accounts…</p>}
        {accounts?.length === 0 && <p>No account yet. Add your MT5 account, or a paper one with pretend money.</p>}
        {accounts && accounts.length > 0 && (
          <ul className="sheet-list">
            {accounts.map((a) => (
              <li key={a.id}>
                <button type="button" className="sheet-row" onClick={() => desk.open({ at: "manage", id: a.id })}>
                  <span><strong>{a.id === current?.id ? "✓ " : ""}{accountLabel(a)}</strong><span className="muted small">{accountKind(a)}{a.id === current?.id ? ", in use" : ""}</span></span>
                  <span className="chevron" aria-hidden="true">›</span>
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="row-actions">
          <button type="button" className="primary" onClick={() => desk.open({ at: "add" })}>Add an account</button>
          <button type="button" onClick={() => desk.open()}>Switch or arm</button>
        </div>
        <p className="muted small">{siteOf(brand).name} matches MT5 numbers to its broker records to confirm you are its client. Signals start once one is confirmed.</p>
      </section>
      <ArmedAccounts />
    </Page>
  );
}

function About() {
  const site = siteOf(useApp().brand);
  return (
    <Page title="About">
      <ul className="settings-links">
        <li><Link to="/terms">Terms and privacy</Link></li>
        <li><Link to="/licences">Licences</Link></li>
        {site.partners && <li><Link to="/partners">White label</Link></li>}
        {site.partners && <li><Link to="/affiliates">Partner programme</Link></li>}
      </ul>
    </Page>
  );
}

/** `appearance` is the theme and colour choices, owned by the app shell. */
export function SettingsPage({ view, appearance }: { view: SettingsView; appearance: ReactNode }) {
  switch (view) {
    case "accounts": return <Accounts />;
    case "appearance": return (
      <Page title="Appearance">
        <section className="card"><div className="toolbar">{appearance}</div></section>
        <section className="card" aria-labelledby="bar-title"><h2 id="bar-title">What is on the bar</h2><TabChoice /></section>
      </Page>
    );
    case "ai": return (
      <Page title="AI and access">
        <section className="card">
          <ul className="settings-links">
            <li>
              <Link to="/ai">AI Desk &amp; Data Provider Keys</Link>
              <span className="muted small">
                Nexus-MoE Router, offline TradeLM v5 WASM chat, Live Drift Guard, and Brand / BYOK API keys (Finnhub, FRED, AlphaVantage).
              </span>
            </li>
          </ul>
        </section>
        <OwnComputers />
        <AccessTokens />
      </Page>
    );
    case "data": return <Page title="Your data"><YourData /></Page>;
    case "about": return <About />;
    // The list itself: on a phone it is the page; beside it on a wide screen, the accounts are open.
    case null: return <div className="settings-first"><Accounts title="Settings" /></div>;
  }
}
