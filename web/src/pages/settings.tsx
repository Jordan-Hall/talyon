// Settings: how the site looks, and the way to everything about your sign-in
// and the apps. Trading rules have their own places (Trade management,
// Strategy lab), linked from here as on the Android app.

import type { ReactNode } from "react";

import { Link } from "../app/router";
import { Page } from "../ui/ui";

/** `appearance` is the theme and colour choices, owned by the app shell. */
export function SettingsPage({ appearance }: { appearance: ReactNode }) {
  return (
    <Page title="Settings" intro="How the site looks, your sign-in, and the apps.">
      <section className="panel settings-section" aria-labelledby="settings-look">
        <h2 id="settings-look">Appearance</h2>
        <div className="toolbar">{appearance}</div>
      </section>
      <section className="panel settings-section" aria-labelledby="settings-trading">
        <h2 id="settings-trading">Trading</h2>
        <ul className="settings-links">
          <li>
            <Link to="/trade-management">Trade management</Link>
            <span className="muted small">Account limits, breakeven, trailing stop and layering.</span>
          </li>
          <li>
            <Link to="/strategies">Strategy lab</Link>
            <span className="muted small">Build, test and run strategies; chart scripts.</span>
          </li>
          <li>
            <Link to="/trade/local">MT5 accounts</Link>
            <span className="muted small">Log in to an MT5 account in this browser, or switch account.</span>
          </li>
          <li>
            <Link to="/ai">AI Desk &amp; Data Provider Keys</Link>
            <span className="muted small">
              Nexus-MoE Router, offline TradeLM v5 WASM chat, Live Drift Guard, and Brand / BYOK API keys (Finnhub, FRED, AlphaVantage).
            </span>
          </li>
        </ul>
      </section>
      <section className="panel settings-section" aria-labelledby="settings-account">
        <h2 id="settings-account">Account and app</h2>
        <ul className="settings-links">
          <li>
            <Link to="/account/security">Sign-in and security</Link>
          </li>
          <li>
            <Link to="/account/details">Your details</Link>
          </li>
          <li>
            <Link to="/app">Get the app</Link>
            <span className="muted small">Android, Windows, macOS and Linux.</span>
          </li>
          <li>
            <Link to="/licences">Licences</Link>
          </li>
          <li>
            <Link to="/terms">Terms and privacy</Link>
          </li>
        </ul>
      </section>
    </Page>
  );
}
